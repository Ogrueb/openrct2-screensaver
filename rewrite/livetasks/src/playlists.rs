//! Playlist files the tasks write: new entries, new playlists, names and files for them.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use imports::paths::relpath;
use parkdata::livefile;
use parkdata::nedesigns::Catalogue;
use parkdata::parkinfo::park_entry;
use parkdata::profiles::parse_toml;
use parkdata::pytext::{abspath, basename, is_space, join, splitext};
use parkdata::pyval::py_eq;
use pipeline::edits::{park_key, slug};
use pipeline::Table;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::fsutil::{copy2, read_utf8};
use crate::registry::registered_playlists;

/// The `[views]` a playlist starts with, as the settings page starts one.
pub const NEW_PLAYLIST_VIEWS: [(&str, &str); 2] = [("motion", "pans"), ("pan", "auto")];

/// A TOML basic string (JSON's escapes are TOML's).
pub use imports::importer::toml_string;

/// A park's `file` for a playlist: relative to the playlist's folder.
pub fn entry_file(path: &str, playlist_path: &str) -> String {
    let base = abspath(playlist_path);
    let folder = base.rsplit_once('/').map_or("", |(dir, _)| if dir.is_empty() { "/" } else { dir });
    relpath(&abspath(path), folder).replace('\\', "/")
}

/// Writes a playlist's new text (read back first), the old file as `<playlist>.bak`.
pub fn write_playlist_text(path: &str, text: &str) -> Result<()> {
    parse_toml(text)?;
    if Path::new(path).exists() {
        copy2(Path::new(path), Path::new(&format!("{path}.bak")))?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn parse(text: &str) -> Result<Table> {
    Ok(parse_toml(text)?)
}

/// Whether the text has a `[[park]]` section line.
fn has_park_table(raw: &str) -> bool {
    raw.split('\n').any(|line| {
        let rest = line.trim_start_matches(is_space);
        let Some(rest) = rest.strip_prefix("[[") else { return false };
        let Some(rest) = rest.trim_start_matches(is_space).strip_prefix("park") else { return false };
        rest.trim_start_matches(is_space).starts_with("]]")
    })
}

/// The comment lines the text opens with, as header text for a rewritten file.
fn leading_comment(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.split_inclusive('\n') {
        let Some(body) = line.strip_suffix('\n') else { break };
        if !body.trim_start_matches([' ', '\t']).starts_with('#') {
            break;
        }
        let body = body.strip_suffix('\r').unwrap_or(body);
        lines.push(body.strip_prefix('#').map_or_else(String::new, |rest| rest.trim_start_matches(' ').to_owned()));
    }
    lines.join("\n")
}

/// Adds the park file or download to the playlist as a new `[[park]]` (comments kept), or ticks it on again when
/// the playlist has it unticked. Returns the line for the user and the reason, if any, loose objects need
/// installing. `uncredited`: there are no builders to credit (an RCT save converted for it).
pub fn add_park_entry(catalogue: &Catalogue, playlist_path: &str, park_path: &str, uncredited: bool) -> Result<(String, Option<String>)> {
    let (entry, reason) = park_entry(catalogue, park_path)?;
    let Some(entry) = entry else {
        let reason = reason.unwrap_or_default();
        return Err(Error::value(if reason.contains("needs") || reason.contains("need ") {
            format!("{reason}; add it with the settings page's folder scan, which converts and installs")
        } else {
            reason
        }));
    };
    let raw = read_utf8(Path::new(playlist_path))?;
    let data = parse(&raw)?;
    let base_text = abspath(playlist_path);
    let base = base_text.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    let entry_path = entry.get("file").and_then(Value::as_str).unwrap_or_default().to_owned();
    let mut new = Table::new();
    new.insert("file".into(), Value::from(entry_file(&entry_path, playlist_path)));
    let key = park_key(&new)?;
    let parks: Vec<Value> = match data.get("park") {
        None => Vec::new(),
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return Err(Error::value("park is not a list")),
    };
    for e in &parks {
        let table = e.as_object().ok_or_else(|| Error::value("a park is a table"))?;
        let file = table.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))?;
        let same = abspath(&join(&base, file)) == entry_path && !table.get("member").is_some_and(parkdata::pyval::truthy);
        let in_use = table.get("use").is_none_or(parkdata::pyval::truthy);
        if same && in_use {
            return Err(Error::value(format!("{} is in the playlist already", basename(park_path))));
        }
        if same {
            let mut changed = data.clone();
            if let Some(Value::Array(list)) = changed.get_mut("park") {
                if let Some(Value::Object(c)) = list.iter_mut().find(|c| py_eq(c, e)) {
                    c.shift_remove("use");
                }
            }
            let value = Value::Object(changed);
            let text = match textkit::tomlwrite::patch(&raw, &value)?.filter(|t| !t.is_empty()) {
                Some(t) => t,
                None => textkit::tomlwrite::dumps(&value, "")?,
            };
            write_playlist_text(playlist_path, &text)?;
            return Ok((format!("Ticked {} on again", basename(park_path)), reason));
        }
        if park_key(table)? == key {
            return Err(Error::value(format!("the playlist has another park with the file name {key}; rename one of the files")));
        }
    }
    let mut block = format!("[[park]]\nfile = {}\n", toml_string(new["file"].as_str().unwrap_or_default()));
    match entry.get("author").filter(|a| parkdata::pyval::truthy(a)) {
        Some(author) => {
            block.push_str(&format!("author = {}\n", toml_string(author.as_str().unwrap_or_default())));
            new.insert("author".into(), author.clone());
        }
        None if uncredited => {
            block.push_str("author = false  # an RCT save: no builders to credit\n");
            new.insert("author".into(), Value::Bool(false));
        }
        None => {}
    }
    let text = if data.get("park").is_some_and(parkdata::pyval::truthy) && !has_park_table(&raw) {
        // parks written as one inline list: TOML can't extend it with a [[park]], so the file is written anew
        // with its parks as tables, its header comment kept
        let mut changed = data.clone();
        if let Some(Value::Array(list)) = changed.get_mut("park") {
            list.push(Value::Object(new));
        }
        let header = leading_comment(&raw);
        textkit::tomlwrite::dumps(&Value::Object(changed), header.trim_matches('\n'))?
    } else if !parkdata::pytext::strip(&raw).is_empty() {
        format!("{}\n\n{block}", raw.trim_end_matches('\n'))
    } else {
        block
    };
    write_playlist_text(playlist_path, &text)?;
    Ok((format!("Added {} to {}", basename(park_path), basename(playlist_path)), reason))
}

/// The name and file for a new playlist: a name no registered playlist or installed sequence has, and a file in
/// the user's playlists folder no other playlist uses.
pub fn new_playlist_target(user_dir: &Path, title: &str) -> Result<(String, String)> {
    let folder = user_dir.join("screensaver").join("playlists");
    let mut taken: BTreeSet<String> = registered_playlists(user_dir).keys().cloned().collect();
    let sequences = user_dir.join("sequence");
    if sequences.is_dir() {
        for entry in fs::read_dir(&sequences)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            taken.insert(splitext(&name).0.to_owned());
        }
    }
    let (mut name, mut n) = (title.to_owned(), 1);
    while taken.contains(&name) || folder.join(format!("{}.toml", slug(&name, 60))).exists() {
        n += 1;
        name = format!("{title} {n}");
    }
    let file = folder.join(format!("{}.toml", slug(&name, 60)));
    Ok((name, parkdata::pytext::path_text(&file)))
}

/// Edits the game kept for an earlier playlist of this name are not the new playlist's.
pub fn forget_old_live(playlist: &str, name: &str, user_dir: &Path) -> Result<()> {
    if let Some(live) = livefile::for_playlist(Path::new(playlist), name, Some(user_dir), false)? {
        livefile::mark_baked(&live, Some(user_dir), "bake")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_relative_to_the_playlist() {
        assert_eq!(entry_file("/a/b/park.zip", "/a/c/list.toml"), "../b/park.zip");
        assert_eq!(entry_file("/a/c/park.zip", "/a/c/list.toml"), "park.zip");
    }

    #[test]
    fn park_tables_are_found_by_line() {
        assert!(has_park_table("name = 1\n  [[ park ]]\nfile = 2\n"));
        assert!(!has_park_table("park = [{file = 'a'}]\n# [[park]]\n"));
    }

    #[test]
    fn the_header_comment_is_taken_from_the_top() {
        assert_eq!(leading_comment("# one\n#two\n  # not\nname = 1\n"), "one\ntwo\n");
        assert_eq!(leading_comment("name = 1\n# late\n"), "");
    }
}
