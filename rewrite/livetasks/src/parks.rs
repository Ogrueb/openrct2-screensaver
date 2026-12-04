//! Parks and new playlists from the game: adding parks, making a playlist of a folder or of the gallery's picks,
//! copying a playlist.

use std::fs;
use std::io::Write;
use std::path::Path;

use imports::importer::{install_loose, run, RunOptions};
use imports::owners::OBJECT_SUBDIR;
use parkdata::nedesigns::Catalogue;
use parkdata::parkinfo::{fallback_name, park_entry, scan_folder};
use parkdata::pytext::{abspath, basename, is_space, join, normpath, splitext};
use pipeline::assets::Assets;
use pipeline::edits::{edits_path, park_key, slug};
use pipeline::Table;
use serde_json::{json, Value};

use crate::clock::now_secs;
use crate::error::{Error, Result};
use crate::fsutil::{copy2, copy_tree, read_utf8};
use crate::live::{bake_live, live_build};
use crate::playlists::{
    add_park_entry, entry_file, forget_old_live, new_playlist_target, write_playlist_text, NEW_PLAYLIST_VIEWS,
};
use crate::registry::{live_build_paths, register_generator, registered_playlist, registered_playlists};
use crate::task::Task;

const OBJECTS_NOTE: &str = "Restart the game to load the objects just installed in your object folder, then build again";

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// What importing downloads into a library gave back.
pub struct Downloads {
    /// The playlist's entries, files absolute.
    pub entries: Vec<Table>,
    /// How many object files were new.
    pub new_objects: usize,
    /// The paths of its objects that were there already.
    pub had: Vec<String>,
}

/// RCT saves converted and loose objects installed, as the settings page's folder scan does, into the park
/// library `library`.
pub fn import_downloads(
    assets: &Assets,
    paths: &[String],
    library: &str,
    title: &str,
    user_dir: &Path,
    openrct2: Option<&str>,
    task: &mut Task,
) -> Result<Downloads> {
    let mut options = RunOptions::new(paths.to_vec(), library.to_owned());
    options.openrct2 = openrct2.map(str::to_owned);
    options.user_dir = Some(parkdata::pytext::path_text(user_dir));
    options.name = title.to_owned();
    let done = run(&options, &assets.catalogue, &mut std::io::sink())?;
    for rec in &done.records {
        for w in &rec.warnings {
            task.note("warn", &format!("{}: {w}", rec.folder), None);
        }
        if rec.kind == Some(imports::record::Kind::Legacy) && rec.file.is_some() {
            let shown = rec.name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&rec.folder);
            let ext = splitext(rec.member.as_deref().unwrap_or_default()).1.to_uppercase();
            task.note("info", &format!("{shown}: converted from {}", ext.trim_start_matches('.')), None);
        }
    }
    let data = pipeline::props::read_playlist(Path::new(&done.playlist))?;
    // (files absolute: the playlist that takes them lives elsewhere)
    let mut entries = Vec::new();
    for e in parkdata::pyval::items(data.get("park").unwrap_or(&Value::Null))? {
        let mut entry = e.as_object().cloned().ok_or_else(|| Error::value("a park is a table"))?;
        let file = entry.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))?.to_owned();
        entry.insert("file".into(), Value::from(join(library, &file)));
        if let Some(Value::Array(list)) = entry.get("companions").filter(|c| parkdata::pyval::truthy(c)) {
            let moved: Vec<Value> = list.iter().filter_map(Value::as_str).map(|c| Value::from(join(library, c))).collect();
            entry.insert("companions".into(), Value::Array(moved));
        }
        entries.push(entry);
    }
    let ours = format!("{}/", join(&join(&parkdata::pytext::path_text(user_dir), "object"), OBJECT_SUBDIR).trim_end_matches('/'));
    let mut had: Vec<String> = done
        .records
        .iter()
        .flat_map(|r| r.object_list())
        .filter_map(|o| o.installed.clone())
        .filter(|i| !i.is_empty() && abspath(i).starts_with(&ours))
        .collect();
    had.sort();
    had.dedup();
    Ok(Downloads { entries, new_objects: done.installed, had })
}

/// The restart note for a download's loose objects: new files need a restart; files installed earlier need one
/// only if the game started before them, so files from the last day get a note with when they were installed
/// (`installed`, in milliseconds), which the game leaves out when it started after that.
pub fn objects_notes(task: &mut Task, new: usize, had: &[String], park: Option<&str>) {
    if new > 0 {
        task.note("warn", OBJECTS_NOTE, park);
        return;
    }
    let cutoff = now_secs() - 86_400.0;
    let times: Vec<f64> = had
        .iter()
        .filter(|f| Path::new(f).is_file())
        .filter_map(|f| fs::metadata(f).and_then(|m| m.modified()).ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .filter(|t| *t > cutoff)
        .collect();
    if let Some(latest) = times.iter().copied().reduce(f64::max) {
        let when = crate::clock::minute_stamp(latest);
        task.note_with(
            "warn",
            &format!("Restart the game to load its objects (installed in your object folder at {when}), then build again"),
            park,
            "installed",
            json!((latest * 1000.0) as i64),
        );
    }
}

/// Whether the reason a park can't be read in place is one the importer handles (a save to convert, loose
/// objects to install).
pub fn needs_import(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| r.contains("needs converting") || r.contains("need installing") || r.contains("needs installing"))
}

/// The parks the user ticked in the game's gallery (the engine writes them one path per line).
pub fn read_park_list(path: &Path) -> Result<Vec<String>> {
    let text = read_utf8(path)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n").replace('\r', "\n");
    let paths: Vec<String> = text.split('\n').map(|l| l.trim_matches(is_space)).filter(|l| !l.is_empty()).map(abspath).collect();
    if paths.is_empty() {
        return Err(Error::value("no parks were picked"));
    }
    Ok(paths)
}

fn added_library(user_dir: &Path, park_path: &str) -> String {
    let stem = splitext(basename(park_path)).0.to_owned();
    let folder = user_dir.join("screensaver").join("library").join("added").join(slug(&stem, 40));
    parkdata::pytext::path_text(&folder)
}

fn no_openrct2(openrct2: Option<&str>) -> &'static str {
    if openrct2.is_some() {
        ""
    } else {
        " (no OpenRCT2 to convert it with)"
    }
}

/// Adds one park file, download or RCT save to the playlist `source` (converted or its objects installed where
/// needed). Returns the line for the user and the park's key.
pub fn add_one_park(
    assets: &Assets,
    source: &str,
    park_path: &str,
    user_dir: &Path,
    openrct2: Option<&str>,
    task: &mut Task,
) -> Result<(String, String)> {
    let (entry, reason) = park_entry(&assets.catalogue, park_path)?;
    let openrct2 = openrct2.filter(|e| !e.is_empty());
    if entry.is_some() && needs_import(reason.as_deref()) {
        // a download that ships loose objects: they go into the object folder, the park is read in place
        let (line, _) = add_park_entry(&assets.catalogue, source, park_path, false)?;
        let added = park_key(&file_only(park_path))?;
        let (new, had) = install_loose(park_path, Some(user_dir))?;
        objects_notes(task, new, &had, Some(&added));
        Ok((line, added))
    } else if needs_import(reason.as_deref()) {
        // an RCT save: converted into a library of its own
        let library = added_library(user_dir, park_path);
        let got = import_downloads(assets, &[park_path.to_owned()], &library, "Added", user_dir, openrct2, task)?;
        let Some(first) = got.entries.first() else {
            return Err(Error::value(format!("{} could not be imported{}", basename(park_path), no_openrct2(openrct2))));
        };
        let file = first.get("file").and_then(Value::as_str).unwrap_or_default();
        let uncredited = first.get("author") == Some(&Value::Bool(false));
        let (line, _) = add_park_entry(&assets.catalogue, source, file, uncredited)?;
        let added = park_key(first)?;
        objects_notes(task, got.new_objects, &got.had, Some(&added));
        Ok((line, added))
    } else {
        let (line, _) = add_park_entry(&assets.catalogue, source, park_path, false)?;
        Ok((line, park_key(&file_only(park_path))?))
    }
}

fn file_only(path: &str) -> Table {
    Table::from_iter([("file".to_owned(), Value::from(path))])
}

/// Adds the parks the user picked in the game to the playlist installed as title sequence `name` (the game's
/// edits baked in first), then builds it as `--live-build` does. A park that can't be added is reported and the
/// rest go in; with none added, nothing is built. The result goes to `task-add.json`. Returns the exit code.
pub fn live_add(assets: &Assets, name: &str, park_paths: &[String], user_dir: &Path, openrct2: Option<&str>, say: &mut dyn Write) -> Result<i32> {
    let first = park_paths.first().map_or("", String::as_str);
    let mut task = Task::new("add", user_dir, &[("sequence", json!(name)), ("path", json!(first))])?;
    match add_task(assets, &mut task, name, park_paths, user_dir, openrct2) {
        Ok(()) => live_build(assets, name, user_dir, false, say),
        Err(e) => task.failed("Adding the park", &e),
    }
}

fn add_task(assets: &Assets, task: &mut Task, name: &str, park_paths: &[String], user_dir: &Path, openrct2: Option<&str>) -> Result<()> {
    task.write(&[("ok", Value::Null)])?;
    let source = registered_playlist(name, user_dir)?;
    if let Some(took) = bake_live(&source, name, user_dir)? {
        task.note("info", &took, None);
    }
    let (mut added, mut failed) = (Vec::new(), Vec::new());
    for park_path in park_paths {
        match add_one_park(assets, &source, park_path, user_dir, openrct2, task) {
            Ok((line, key)) => {
                task.note("ok", &line, None);
                added.push(key);
            }
            Err(e) if park_paths.len() == 1 => return Err(e),
            Err(e) => failed.push(format!("{}: {}", basename(park_path), e.message())),
        }
    }
    for line in &failed {
        task.note("warn", &format!("Not added: {line}"), None);
    }
    if added.is_empty() {
        return Err(Error::value(format!("none of the {} parks could be added", park_paths.len())));
    }
    register_generator(user_dir, name, &source)?; // (the playlists list counts the new parks)
    // (`park`: the first one's key, for the game to go to it once built)
    task.finish(&[("playlist", json!(source)), ("park", json!(added[0])), ("parks", json!(added))])
}

/// A park's name before its first build, without reading the park: the catalogue's, else the download's or file's.
pub fn draft_name(catalogue: &Catalogue, entry: &Table) -> String {
    let file = entry.get("file").and_then(Value::as_str).unwrap_or_default();
    let named = || -> Result<String> {
        if let Some(ne) = catalogue.match_download(file, None)? {
            return Ok(ne.name);
        }
        let member = entry.get("member").and_then(Value::as_str).filter(|m| !m.is_empty());
        Ok(fallback_name(file, member, None)?.0)
    };
    named().unwrap_or_else(|_| splitext(basename(file)).0.to_owned()) // (a name is all this is for)
}

fn new_playlist(name: &str, entries: &[Table], path: &str) -> Value {
    let parks: Vec<Value> = entries
        .iter()
        .map(|e| {
            let mut e = e.clone();
            let file = e.get("file").and_then(Value::as_str).unwrap_or_default().to_owned();
            e.insert("file".into(), Value::from(entry_file(&file, path)));
            if let Some(Value::Array(list)) = e.get("companions").filter(|c| parkdata::pyval::truthy(c)) {
                let moved: Vec<Value> = list.iter().filter_map(Value::as_str).map(|c| Value::from(entry_file(c, path))).collect();
                e.insert("companions".into(), Value::Array(moved));
            }
            Value::Object(e)
        })
        .collect();
    let views: serde_json::Map<String, Value> = NEW_PLAYLIST_VIEWS.iter().map(|(k, v)| ((*k).to_owned(), Value::from(*v))).collect();
    json!({"name": name, "order": "playlist", "layout": "plugin", "park_plugins": true, "views": views, "park": parks})
}

fn draft_parks(catalogue: &Catalogue, entries: &[Table]) -> Result<Value> {
    let mut parks = Vec::new();
    for e in entries {
        parks.push(json!({"key": park_key(e)?, "name": draft_name(catalogue, e)}));
    }
    Ok(Value::Array(parks))
}

/// Makes a new playlist of the parks in the folder the user picked in the game's folder dialog, every park and
/// download read in place; the playlist is written to `<user dir>/screensaver/playlists` and registered. No build
/// follows. The result goes to `task-new.json`. Returns the exit code.
pub fn live_new(assets: &Assets, folder: &str, user_dir: &Path, openrct2: Option<&str>) -> Result<i32> {
    let mut task = Task::new("new", user_dir, &[("path", json!(folder))])?;
    match new_task(assets, &mut task, folder, user_dir, openrct2) {
        Ok(()) => Ok(0),
        Err(e) => task.failed("New playlist", &e),
    }
}

fn new_task(assets: &Assets, task: &mut Task, folder: &str, user_dir: &Path, openrct2: Option<&str>) -> Result<()> {
    task.write(&[("ok", Value::Null)])?;
    let (mut entries, mut reasons) = scan_folder(&assets.catalogue, folder)?;
    let (mut new_objects, mut had) = (0, Vec::new());
    let last = basename(&normpath(folder)).to_owned();
    let last = if last.is_empty() { "parks".to_owned() } else { last };
    let title = format!("RCT Screensaver {last}");
    if reasons.iter().any(|r| needs_import(Some(r))) {
        // RCT saves or loose objects: the folder goes through the importer into a library, as the settings page's scan does
        task.note("info", &format!("Converting saves and installing objects from {folder}"), None);
        let library = user_dir.join("screensaver").join("library").join(slug(&last, 40));
        let got = import_downloads(assets, &[folder.to_owned()], &parkdata::pytext::path_text(&library), &title, user_dir, openrct2.filter(|e| !e.is_empty()), task)?;
        (entries, new_objects, had) = (got.entries, got.new_objects, got.had);
        reasons.clear();
    }
    if entries.is_empty() {
        let why = if reasons.is_empty() { String::new() } else { format!(" ({})", reasons.join("; ")) };
        return Err(Error::value(format!("no parks in {folder}{why}")));
    }
    let (name, path) = new_playlist_target(user_dir, &title)?;
    if let Some(dir) = Path::new(&path).parent() {
        fs::create_dir_all(dir)?;
    }
    let data = new_playlist(&name, &entries, &path);
    write_playlist_text(&path, &textkit::tomlwrite::dumps(&data, &format!("Made in the screensaver's view editor from {folder}"))?)?;
    forget_old_live(&path, &name, user_dir)?;
    register_generator(user_dir, &name, &path)?;
    task.note("ok", &format!("Made \"{name}\" of {} park{} in {folder}", entries.len(), plural(entries.len())), None);
    for reason in &reasons {
        task.note("warn", &format!("{reason}: left out or incomplete"), None);
    }
    objects_notes(task, new_objects, &had, None);
    // its parks for the game's park list, to tick and order before the first build: names from the catalogue or the
    // file, as reading every park would take seconds each
    let parks = draft_parks(&assets.catalogue, &entries)?;
    task.finish(&[("sequence", json!(name)), ("playlist", json!(path)), ("parks", parks)])
}

/// Makes a new playlist of the parks the user ticked in the game's gallery, in their order, in the file named in
/// the game's Save dialog, which names the playlist. Registered, not built. The result goes to `task-new.json`.
/// Returns the exit code.
pub fn live_new_parks(assets: &Assets, park_paths: &[String], to: &str, user_dir: &Path, openrct2: Option<&str>) -> Result<i32> {
    let mut task = Task::new("new", user_dir, &[("path", json!(to))])?;
    match new_parks_task(assets, &mut task, park_paths, to, user_dir, openrct2) {
        Ok(()) => Ok(0),
        Err(e) => task.failed("New playlist", &e),
    }
}

fn new_parks_task(assets: &Assets, task: &mut Task, park_paths: &[String], to: &str, user_dir: &Path, openrct2: Option<&str>) -> Result<()> {
    task.write(&[("ok", Value::Null)])?;
    let mut to = abspath(to);
    if !to.to_lowercase().ends_with(".toml") {
        to.push_str(".toml");
    }
    let name = splitext(basename(&to)).0.to_owned();
    let others = registered_playlists(user_dir);
    if others.get(&name).is_some_and(|other| other.as_str().map(abspath).as_deref() != Some(to.as_str())) {
        return Err(Error::value(format!("a playlist named \"{name}\" exists; give the new one another name")));
    }
    let openrct2 = openrct2.filter(|e| !e.is_empty());
    let (mut entries, mut failed, mut new_objects, mut had) = (Vec::<Table>::new(), Vec::<String>::new(), 0usize, Vec::<String>::new());
    let mut seen = std::collections::BTreeSet::new();
    for park_path in park_paths {
        let mut one = || -> Result<Table> {
            let (entry, reason) = park_entry(&assets.catalogue, park_path)?;
            let entry = match entry {
                Some(entry) if needs_import(reason.as_deref()) => {
                    let (new, old) = install_loose(park_path, Some(user_dir))?;
                    new_objects += new;
                    had.extend(old);
                    entry
                }
                _ if needs_import(reason.as_deref()) => {
                    let library = added_library(user_dir, park_path);
                    let got = import_downloads(assets, std::slice::from_ref(park_path), &library, "Added", user_dir, openrct2, task)?;
                    let Some(first) = got.entries.into_iter().next() else {
                        return Err(Error::value(format!("could not be imported{}", no_openrct2(openrct2))));
                    };
                    new_objects += got.new_objects;
                    had.extend(got.had);
                    first
                }
                Some(entry) => entry,
                None => return Err(Error::value(reason.unwrap_or_default())),
            };
            if !seen.insert(park_key(&entry)?) {
                return Err(Error::value("another picked park has the same file name"));
            }
            Ok(entry)
        };
        match one() {
            Ok(entry) => entries.push(entry),
            Err(e) => failed.push(format!("{}: {}", basename(park_path), e.message())),
        }
    }
    if entries.is_empty() {
        let why = if failed.is_empty() { String::new() } else { format!(" ({})", failed.join("; ")) };
        return Err(Error::value(format!("none of the {} parks could be used{why}", park_paths.len())));
    }
    if let Some(dir) = Path::new(&to).parent() {
        fs::create_dir_all(dir)?;
    }
    let data = new_playlist(&name, &entries, &to);
    write_playlist_text(&to, &textkit::tomlwrite::dumps(&data, "Made in the screensaver's park gallery")?)?;
    forget_old_live(&to, &name, user_dir)?;
    register_generator(user_dir, &name, &to)?;
    task.note("ok", &format!("Made \"{name}\" of {} park{}", entries.len(), plural(entries.len())), None);
    for line in &failed {
        task.note("warn", &format!("Left out: {line}"), None);
    }
    objects_notes(task, new_objects, &had, None);
    let parks = draft_parks(&assets.catalogue, &entries)?;
    task.finish(&[("sequence", json!(name)), ("playlist", json!(to)), ("parks", parks)])
}

/// Copies the playlist installed as title sequence `name` (the game's edits baked in first) to the file the user
/// named in the game's Save dialog, named after the file, with its views file; park paths follow the new folder.
/// Registered, not built. The result goes to `task-copy.json`. Returns the exit code.
pub fn live_copy(name: &str, to: &str, user_dir: &Path) -> Result<i32> {
    let mut task = Task::new("copy", user_dir, &[("path", json!(to))])?;
    match copy_task(&mut task, name, to, user_dir) {
        Ok(()) => Ok(0),
        Err(e) => task.failed("Duplicating the playlist", &e),
    }
}

fn copy_task(task: &mut Task, name: &str, to: &str, user_dir: &Path) -> Result<()> {
    task.write(&[("ok", Value::Null)])?;
    let source = registered_playlist(name, user_dir)?;
    let mut to = abspath(to);
    if !to.to_lowercase().ends_with(".toml") {
        to.push_str(".toml");
    }
    if to == abspath(&source) {
        return Err(Error::value("that is the playlist's own file; give the copy another name"));
    }
    let new_name = splitext(basename(&to)).0.to_owned();
    let others = registered_playlists(user_dir);
    let taken = others.get(&new_name).is_some_and(|other| other.as_str().map(abspath).as_deref() != Some(to.as_str()));
    if new_name == name || taken {
        return Err(Error::value(format!("a playlist named \"{new_name}\" exists; give the copy another name")));
    }
    if let Some(took) = bake_live(&source, name, user_dir)? {
        task.note("info", &took, None);
    }
    let raw = read_utf8(Path::new(&source))?;
    let mut data = parkdata::profiles::parse_toml(&raw)?;
    let source_abs = abspath(&source);
    let base = source_abs.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    data.insert("name".into(), Value::from(new_name.as_str()));
    if let Some(Value::Array(parks)) = data.get_mut("park") {
        for e in parks {
            let file = e.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))?.to_owned();
            if let Value::Object(m) = e {
                m.insert("file".into(), Value::from(entry_file(&normpath(&join(&base, &file)), &to)));
            }
        }
    }
    if let Some(dir) = Path::new(&to).parent() {
        fs::create_dir_all(dir)?;
    }
    let value = Value::Object(data);
    let text = match textkit::tomlwrite::patch(&raw, &value)?.filter(|t| !t.is_empty()) {
        Some(t) => t,
        None => textkit::tomlwrite::dumps(&value, "")?,
    };
    write_playlist_text(&to, &text)?;
    if Path::new(&edits_path(&source)).exists() {
        copy2(Path::new(&edits_path(&source)), Path::new(&edits_path(&to)))?;
    }
    forget_old_live(&to, &new_name, user_dir)?;
    register_generator(user_dir, &new_name, &to)?;
    // the playing build goes along, so the game plays the copy at once without a rebuild: the installed sequence,
    // copied where the game takes builds from
    let installed = user_dir.join("sequence").join(name);
    let mut built = false;
    if installed.join("script.txt").is_file() {
        let (out_dir, _) = live_build_paths(&new_name, user_dir);
        let target = out_dir.join(&new_name);
        if target.is_dir() {
            fs::remove_dir_all(&target)?;
        }
        copy_tree(&installed, &target)?;
        built = true;
    }
    task.note("ok", &format!("Copied \"{name}\" to \"{new_name}\" ({to})"), None);
    task.finish(&[("sequence", json!(new_name)), ("playlist", json!(to)), ("built", json!(built))])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_saves_and_loose_objects_need_the_importer() {
        assert!(needs_import(Some("a.sv6 is an RCT save (needs converting)")));
        assert!(needs_import(Some("a.zip ships loose objects (need installing)")));
        assert!(!needs_import(Some("a.txt is not a park")));
        assert!(!needs_import(None));
    }

    #[test]
    fn a_pick_list_needs_a_path() {
        let dir = std::env::temp_dir().join(format!("livetasks-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("picked.txt");
        fs::write(&file, "\u{feff}/x/a.park\r\n\r\n  /x/b.park \n").unwrap();
        assert_eq!(read_park_list(&file).unwrap(), ["/x/a.park", "/x/b.park"]);
        fs::write(&file, "\n \n").unwrap();
        assert!(read_park_list(&file).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
