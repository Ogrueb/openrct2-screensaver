//! `bakelive`: the game's live edits written into the playlist files.

use std::io::Write;
use std::path::{Path, PathBuf};

use parkdata::livefile;
use parkdata::pytext::splitext;
use pipeline::cli::{self, Arg, Nargs, Outcome, Spec};
use pipeline::props::playlist_name;
use pipeline::settings::write_park_settings;
use serde_json::{Map, Value};

use crate::clock::minute_stamp;
use crate::edits::{merge_edits, write_props};
use crate::error::Result;

const DESCRIPTION: &str = "Bake the game's live edits into the playlist files.";

fn names(summary: &Value, key: &str) -> Vec<String> {
    summary.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

/// What a live file holds, in a line.
pub fn describe(live: &Map<String, Value>) -> Result<String> {
    let s = livefile::summary(live)?;
    let mut parts = Vec::new();
    if !names(&s, "views").is_empty() {
        parts.push(format!("views of {}", names(&s, "views").join(", ")));
    }
    if !names(&s, "resets").is_empty() {
        parts.push(format!("reset {}", names(&s, "resets").join(", ")));
    }
    if !names(&s, "props").is_empty() {
        parts.push(format!("properties {}", names(&s, "props").join(", ")));
    }
    if s.get("order").and_then(Value::as_bool) == Some(true) {
        parts.push("park order".to_owned());
    }
    let saved = live.get("saved").filter(|v| parkdata::pyval::truthy(v)).map_or(Ok(0.0), parkdata::pyval::to_float)?;
    let shown = if parts.is_empty() { "nothing".to_owned() } else { parts.join("; ") };
    Ok(format!("{shown} (saved {})", minute_stamp(saved / 1000.0)))
}

/// Writes one live file into its playlist's files and marks it baked. Returns the lines to print.
pub fn bake(playlist_path: &str, live: &Map<String, Value>, user_dir: Option<&Path>) -> Result<Vec<String>> {
    let empty = Map::new();
    let edits = live.get("edits").and_then(Value::as_object).unwrap_or(&empty);
    let props = live.get("props").and_then(Value::as_object).unwrap_or(&empty);
    let stem = splitext(playlist_path).0.to_owned();
    let mut lines = Vec::new();
    for (key, reset) in merge_edits(playlist_path, Some(edits))? {
        lines.push(if reset {
            format!("reset to playlist views, old views kept in {stem}.views.bak.json ({key})")
        } else {
            format!("views -> {stem}.views.json ({key})")
        });
    }
    let changed = write_props(playlist_path, props)?;
    if !changed.is_empty() {
        lines.push(format!("{} -> {playlist_path} (the old file in {playlist_path}.bak)", changed.join(", ")));
    }
    for park in write_park_settings(Path::new(playlist_path), &Value::Object(props.clone()))? {
        lines.push(format!("park settings of {park} -> its profile in the user folder"));
    }
    livefile::mark_baked(live, user_dir, "bake")?;
    if lines.is_empty() {
        lines.push("nothing to change: the playlist files already hold these edits".to_owned());
    }
    Ok(lines)
}

fn spec() -> Spec {
    Spec::new("bakelive.py", DESCRIPTION)
        .positional("playlist", Nargs::ZeroOrMore, "playlists (TOML) to bake; default: every live file's own")
        .option(Arg::value(&["--user-dir"], "user_dir", "USER_DIR").help(pipeline::build_cli::user_dir_help()))
        .option(Arg::flag(&["--list"], "list").help("list the live files waiting to be baked; change nothing"))
}

/// The `bakelive` command line.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let spec = spec();
    let parsed = match spec.parse(args) {
        Outcome::Run(p) => p,
        Outcome::Help(text) => return cli::finish(out, &text, 0),
        Outcome::Usage(text) => return cli::finish(err, &text, 2),
    };
    let user_dir = parsed.text("user_dir").map(PathBuf::from);
    match jobs_and_bake(parsed.positionals(), parsed.flag("list"), user_dir.as_deref(), out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}

fn jobs_and_bake(playlists: &[String], list_only: bool, user_dir: Option<&Path>, out: &mut dyn Write) -> Result<()> {
    let mut jobs: Vec<(String, Map<String, Value>)> = Vec::new();
    if !playlists.is_empty() {
        for playlist_path in playlists {
            let name = playlist_name(playlist_path, None)?;
            match livefile::for_playlist(Path::new(playlist_path), &name, user_dir, false)? {
                None => writeln!(out, "{playlist_path}: no live edits waiting ({})", livefile::path(&name, user_dir).display())?,
                Some(live) => jobs.push((playlist_path.clone(), live)),
            }
        }
    } else {
        for (file_path, live) in livefile::list_all(user_dir) {
            let sequence = live.get("sequence").and_then(Value::as_str).unwrap_or_default().to_owned();
            let saved = live.get("saved").filter(|v| parkdata::pyval::truthy(v)).map_or(Ok(0.0), parkdata::pyval::to_float)?;
            if saved <= livefile::baked_until(&sequence, user_dir) {
                continue;
            }
            let source = live.get("source").and_then(Value::as_str).filter(|s| Path::new(s).exists());
            let Some(source) = source else {
                let shown = match live.get("source").filter(|v| parkdata::pyval::truthy(v)) {
                    Some(v) => pipeline::text::python_str(v),
                    None => "installed before live files".to_owned(),
                };
                writeln!(
                    out,
                    "{}: its playlist file is not known or gone ({shown}); name it: bakelive.py <playlist>",
                    file_path.display()
                )?;
                continue;
            };
            let now = playlist_name(source, None)?;
            if now != sequence {
                writeln!(out, "{}: {source} is now named {now}; name the playlist to bake it", file_path.display())?;
                continue;
            }
            jobs.push((source.to_owned(), live));
        }
    }
    if jobs.is_empty() {
        writeln!(out, "no live edits waiting in {}", livefile::folder(user_dir).display())?;
        return Ok(());
    }
    for (playlist_path, live) in &jobs {
        writeln!(out, "{playlist_path}: {}", describe(live)?)?;
        if !list_only {
            for line in bake(playlist_path, live, user_dir)? {
                writeln!(out, "  {line}")?;
            }
        }
    }
    Ok(())
}
