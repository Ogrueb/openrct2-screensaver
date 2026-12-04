//! Playlist bundles from the game: exporting one to a file, importing one and building it.

use std::fs;
use std::io::Write;
use std::path::Path;

use imports::bundle::{self, Destinations};
use parkdata::livefile;
use parkdata::profiles;
use parkdata::pytext::{abspath, basename, join, normpath, splitext};
use parkread::park::ParkFile;
use pipeline::assets::Assets;
use pipeline::props::read_playlist;
use serde_json::{json, Value};

use crate::clock::{file_stamp, now_secs};
use crate::error::{Error, Result};
use crate::fsutil::{copy2, read_json};
use crate::live::{bake_live, live_build};
use crate::registry::{register_generator, registered_playlist};
use crate::task::Task;

/// Backups of a replaced file that the folder keeps.
pub const BACKUPS_KEPT: usize = 100;

const CHUNK_PARK: u32 = 6;
const CHUNK_TILES: u32 = 0x30;

/// A park's saved name and map size, read from the file.
fn read_facts(path: &str, member: Option<&str>) -> Result<(String, Vec<Value>)> {
    let (_, data) = parkdata::parkinfo::read_park_bytes(path, member)?;
    let park = ParkFile::parse(&data)?;
    let saved = park.chunk(CHUNK_PARK).ok_or_else(|| Error::value("the park has no park chunk"))?.string()?;
    let mut tiles = park.chunk(CHUNK_TILES).ok_or_else(|| Error::value("the park has no tile chunk"))?;
    let size = vec![json!(tiles.u32()?), json!(tiles.u32()?)];
    Ok((saved, size))
}

/// The user's own profiles (`<user dir>/screensaver/parks`) of the playlist's parks in use: a bundle carries
/// them, as the shipped ones come with every copy of the screensaver.
pub fn user_profile_files(playlist_path: &str, user_dir: &Path) -> Result<Vec<String>> {
    let home = user_dir.join("screensaver");
    let folder = home.join("parks");
    let has_profiles = folder.is_dir() && fs::read_dir(&folder)?.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".toml"));
    if !has_profiles {
        return Ok(Vec::new());
    }
    let mut everything = profiles::load(&profiles::profile_dir(), false)?;
    for (stem, mut profile) in profiles::read_folder(&folder)? {
        if let Value::Object(p) = &mut profile {
            p.insert("source".into(), Value::from("user"));
        }
        everything.insert(stem, profile);
    }
    let data = read_playlist(Path::new(playlist_path))?;
    let base_text = abspath(playlist_path);
    let base = base_text.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    let names = read_json(&home.join("park-cache").join("names.json")).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for e in parkdata::pyval::items(data.get("park").unwrap_or(&Value::Null))? {
        let entry = e.as_object().ok_or_else(|| Error::value("a park is a table"))?;
        if !entry.get("use").is_none_or(parkdata::pyval::truthy) {
            continue;
        }
        let file = entry.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))?;
        let path = normpath(&join(&base, file));
        if !Path::new(&path).exists() {
            continue;
        }
        let member = entry.get("member").and_then(Value::as_str).filter(|m| !m.is_empty());
        let known = names.get(&format!("{}|{}", abspath(&path), member.unwrap_or(""))).filter(|k| parkdata::pyval::truthy(k));
        let found = || -> Result<_> {
            let (saved, size) = match known.filter(|k| k.get("savedName").is_some_and(|s| !s.is_null())) {
                Some(k) => {
                    let size = k.get("mapSize").ok_or_else(|| Error::value("'mapSize'"))?;
                    (k["savedName"].as_str().unwrap_or_default().to_owned(), size.as_array().cloned().unwrap_or_default())
                }
                None => read_facts(&path, member)?,
            };
            Ok(profiles::find(&everything, &Value::Object(entry.clone()), &saved, &size, basename(file))?.cloned())
        };
        let Ok(Some(profile)) = found() else { continue };
        if profile.get("source").and_then(Value::as_str) == Some("user") {
            if let Some(path) = profile.get("path").and_then(Value::as_str) {
                if !out.iter().any(|p| p == path) {
                    out.push(path.to_owned());
                }
            }
        }
    }
    Ok(out)
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// Exports the playlist installed as title sequence `name` to the bundle `out`, which the user picked in the
/// game's Save dialog: the game's edits are saved into the playlist files first, and the bundle carries the park
/// files and the user's profiles of them. The result goes to `task-export.json`. Returns the exit code.
pub fn live_export(name: &str, out: &str, user_dir: &Path, say: &mut dyn Write) -> Result<i32> {
    let mut task = Task::new("export", user_dir, &[("sequence", json!(name)), ("path", json!(out))])?;
    match export_task(&mut task, name, out, user_dir, say) {
        Ok(()) => Ok(0),
        Err(e) => task.failed("Export", &e),
    }
}

fn export_task(task: &mut Task, name: &str, out: &str, user_dir: &Path, say: &mut dyn Write) -> Result<()> {
    task.write(&[("ok", Value::Null)])?;
    let source = registered_playlist(name, user_dir)?;
    if let Some(took) = bake_live(&source, name, user_dir)? {
        task.note("info", &took, None);
    }
    let own = user_profile_files(&source, user_dir)?;
    let manifest = bundle::export(&source, out, true, None, &own, say)?;
    let missing: Vec<&str> = manifest.parks.iter().filter(|p| p.sha256.is_none()).map(|p| p.file.as_str()).collect();
    let shipped = manifest.parks.len() - missing.len();
    let profiles_part = if own.is_empty() { String::new() } else { format!(" and {} profile{}", own.len(), plural(own.len())) };
    task.note("ok", &format!("Exported {shipped} park{}{profiles_part} to {out}", plural(shipped)), None);
    if !missing.is_empty() {
        task.note("warn", &format!("Unticked or missing, listed by name only: {}", missing.join(", ")), None);
    }
    task.finish(&[("profiles", json!(own.len())), ("parks", json!(shipped))])?;
    writeln!(say, "exported {source} to {out}")?;
    Ok(())
}

/// Keeps a copy of a file about to be replaced in `backups/`, the newest `BACKUPS_KEPT` of its name.
fn backup(backups: &Path, path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    fs::create_dir_all(backups)?;
    let base = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    copy2(path, &backups.join(format!("{base}.{}.bak", file_stamp(now_secs()))))?;
    let mut copies: Vec<String> = fs::read_dir(backups)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| f.starts_with(&format!("{base}.")) && f.ends_with(".bak"))
        .collect();
    copies.sort();
    let excess = copies.len().saturating_sub(BACKUPS_KEPT);
    for old in &copies[..excess] {
        fs::remove_file(backups.join(old))?;
    }
    Ok(())
}

struct Imported {
    name: String,
}

fn import_task(task: &mut Task, bundle_path: &str, user_dir: &Path, say: &mut dyn Write) -> Result<Imported> {
    let home = user_dir.join("screensaver");
    let backups = home.join("backups");
    task.write(&[("ok", Value::Null)])?;
    let park_dir = read_json(&home.join("settings.json")).and_then(|s| s.get("folder").and_then(Value::as_str).map(str::to_owned));
    let (playlists, profiles_to, parks_to) = (path_str(&home.join("playlists")), path_str(&home.join("parks")), path_str(&home.join("bundles")));
    let to = Destinations { park_dir: park_dir.as_deref(), playlists: &playlists, profiles: &profiles_to, parks_to: &parks_to, build_to: None };
    let mut failure: Option<Error> = None;
    let mut keep = |path: &Path| {
        if let Err(e) = backup(&backups, path) {
            failure.get_or_insert(e);
        }
    };
    let imported = bundle::import_bundle(bundle_path, &to, &mut keep, say).map_err(|e| match e {
        // (what Python's zipfile says of a file that is no zip)
        imports::Error::Zip(text) if text.contains("Could not find EOCD") => Error::value("File is not a zip file"),
        other => other.into(),
    })?;
    if let Some(e) = failure {
        return Err(e);
    }
    let data = read_playlist(Path::new(&imported.playlist))?;
    let name = match data.get("name").filter(|n| parkdata::pyval::truthy(n)) {
        Some(n) => n.as_str().ok_or_else(|| Error::value("name must be a string"))?.to_owned(),
        None => splitext(basename(&imported.playlist)).0.to_owned(),
    };
    // edits the game kept for an earlier playlist of this name are not the imported playlist's
    if let Some(live) = livefile::for_playlist(Path::new(&imported.playlist), &name, Some(user_dir), false)? {
        livefile::mark_baked(&live, Some(user_dir), "bake")?;
    }
    register_generator(user_dir, &name, &imported.playlist)?;
    let parks = parkdata::pyval::items(data.get("park").unwrap_or(&Value::Null))?.len();
    task.note("ok", &format!("Imported \"{name}\" ({parks} park{}) to {}", plural(parks), imported.playlist), None);
    if !imported.missing.is_empty() {
        task.note("warn", &format!("Not in the bundle or the park folder, left out: {}", imported.missing.join(", ")), None);
    }
    task.finish(&[("sequence", json!(name)), ("playlist", json!(imported.playlist)), ("missing", json!(imported.missing))])?;
    Ok(Imported { name })
}

fn path_str(p: &Path) -> String {
    parkdata::pytext::path_text(p)
}

/// Imports the playlist bundle the user picked in the game's Open dialog into the user's folder, registers it for
/// builds from the game and builds it as a live build. The import's result goes to `task-import.json`, the
/// build's as for `--live-build`. Returns the exit code.
pub fn live_import(assets: &Assets, bundle_path: &str, user_dir: &Path, say: &mut dyn Write) -> Result<i32> {
    let mut task = Task::new("import", user_dir, &[("path", json!(bundle_path))])?;
    match import_task(&mut task, bundle_path, user_dir, say) {
        Ok(imported) => live_build(assets, &imported.name, user_dir, true, say),
        Err(e) => task.failed("Import", &e),
    }
}
