//! What the game may build and where: `generator.json`, the playlists list, the live folder's paths.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use parkdata::livefile;
use parkdata::pytext::{abspath, basename};
use serde_json::{json, Map, Value};

use crate::clock::now_ms;
use crate::error::{Error, Result};
use crate::fsutil::{read_json, tool_program, write_json_atomic};

/// In `<user dir>/screensaver`: what the game runs for `screensaver.build()`.
pub const GENERATOR_FILE: &str = "generator.json";

const WAIT: Duration = Duration::from_secs(5);

fn generator_path(user_dir: &Path) -> PathBuf {
    user_dir.join("screensaver").join(GENERATOR_FILE)
}

/// Whether OpenRCT2 is running (a failure to look says no).
#[cfg(windows)]
pub fn openrct2_running() -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq openrct2.exe", "/NH"])
        .creation_flags(parkdata::process::NO_WINDOW)
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).to_lowercase().contains("openrct2.exe"))
}

/// Whether OpenRCT2 is running (a failure to look says no).
#[cfg(not(windows))]
pub fn openrct2_running() -> bool {
    std::process::Command::new("pgrep")
        .args(["-ix", "openrct2"])
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Refuses an install into a folder that is not there, or while the game runs (unless forced).
pub fn check_installable(user_dir: &Path, force: bool) -> Result<()> {
    if !user_dir.is_dir() {
        return Err(Error::value(format!("OpenRCT2 user directory not found: {} (use --user-dir)", user_dir.display())));
    }
    if openrct2_running() && !force {
        return Err(Error::value("OpenRCT2 is running; close it first (it rewrites plugin.store.json), or pass --force"));
    }
    Ok(())
}

/// Every playlist `generator.json` names, by sequence name.
pub fn registered_playlists(user_dir: &Path) -> Map<String, Value> {
    match read_json(&generator_path(user_dir)).and_then(|d| d.get("playlists").cloned()) {
        Some(Value::Object(playlists)) => playlists,
        _ => Map::new(),
    }
}

/// The playlist file `--install` registered for title sequence `name`; an error when none is known.
pub fn registered_playlist(name: &str, user_dir: &Path) -> Result<String> {
    let source = registered_playlists(user_dir).get(name).cloned();
    match source {
        Some(Value::String(path)) if Path::new(&path).is_file() => Ok(path),
        other => {
            let missing = match &other {
                Some(Value::String(path)) => format!(" ({path} is missing)"),
                _ => String::new(),
            };
            Err(Error::value(format!("no playlist file is known for \"{name}\"{missing}; install it once with mksequence.py --install")))
        }
    }
}

/// Names this program in `generator.json`, with the playlist file the sequence `name` is built from, so the
/// game can rebuild it. Returns the file written.
pub fn register_generator(user_dir: &Path, name: &str, source: &str) -> Result<String> {
    let folder = user_dir.join("screensaver");
    let path = folder.join(GENERATOR_FILE);
    let mut playlists = registered_playlists(user_dir);
    if !source.is_empty() {
        playlists.insert(name.to_owned(), Value::from(abspath(source)));
    }
    let data = json!({
        "version": 1,
        "python": abspath(&tool_program().to_string_lossy()),
        "script": "mksequence",
        "playlists": playlists,
    });
    fs::create_dir_all(&folder)?;
    write_json_atomic(&path, &data, Some(1), WAIT)?;
    write_playlists_list(user_dir, &playlists)?;
    Ok(parkdata::pytext::path_text(&path))
}

/// The playlists the game can build and play (`live/playlists.json`, which the plugin reads), by name: name, file
/// and the number of parks in use.
pub fn write_playlists_list(user_dir: &Path, playlists: &Map<String, Value>) -> Result<()> {
    let mut named: Vec<(&String, &Value)> = playlists.iter().collect();
    named.sort_by_key(|(name, _)| name.to_lowercase());
    let mut out = Vec::new();
    for (name, source) in named {
        let source = source.as_str().ok_or_else(|| Error::value("a registered playlist is a path"))?;
        let mut entry = Map::new();
        entry.insert("name".into(), Value::from(name.as_str()));
        entry.insert("file".into(), Value::from(basename(source)));
        match fs::read(source) {
            Err(_) => {
                entry.insert("missing".into(), Value::Bool(true));
            }
            Ok(bytes) => {
                let text = String::from_utf8(bytes).map_err(|e| Error::value(e.to_string()))?;
                match parkdata::profiles::parse_toml(&text) {
                    Err(parkdata::Error::Toml(_)) => {
                        entry.insert("missing".into(), Value::Bool(true));
                    }
                    Err(e) => return Err(e.into()),
                    Ok(playlist) => {
                        let mut count = 0;
                        for e in playlist.get("park").map_or(Ok(&[][..]), parkdata::pyval::items)? {
                            let table = e.as_object().ok_or_else(|| Error::value("a park is a table"))?;
                            if table.get("use").is_none_or(parkdata::pyval::truthy) {
                                count += 1;
                            }
                        }
                        entry.insert("parks".into(), Value::from(count));
                    }
                }
            }
        }
        out.push(Value::Object(entry));
    }
    let folder = livefile::folder(Some(user_dir));
    fs::create_dir_all(&folder)?;
    let data = json!({"playlistsVersion": 1, "written": now_ms(), "playlists": out});
    write_json_atomic(&folder.join("playlists.json"), &data, Some(1), WAIT)
}

/// Where a build the game started goes: the output folder and the result file the plugin reads.
pub fn live_build_paths(name: &str, user_dir: &Path) -> (PathBuf, PathBuf) {
    let out = user_dir.join("screensaver").join("build").join("live");
    (out, livefile::folder(Some(user_dir)).join(format!("build-{}", livefile::file_name(name))))
}

/// A bundle task's result file in the live folder.
pub fn task_result_path(task: &str, user_dir: &Path) -> PathBuf {
    livefile::folder(Some(user_dir)).join(format!("task-{task}.json"))
}
