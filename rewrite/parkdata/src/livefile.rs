//! The live file: the view editor's edits as the game saves them, outside its storage.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::error::{Error, Result};
use crate::pyval::{to_float, truthy};
use crate::{pyjson, pytext, userdata};

/// The live files' folder in OpenRCT2's user directory (or the one `user_dir` names).
pub fn folder(user_dir: Option<&Path>) -> PathBuf {
    let base = user_dir.map_or_else(userdata::openrct2_dir, Path::to_path_buf);
    base.join("screensaver").join("live")
}

/// The live file's name for a title sequence.
pub fn file_name(sequence: &str) -> String {
    let cleaned: String = sequence
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
        .collect();
    let base: String = cleaned.trim_start_matches('.').chars().take(100).collect();
    format!("{}.json", if base.is_empty() { "playlist" } else { &base })
}

pub fn path(sequence: &str, user_dir: Option<&Path>) -> PathBuf {
    folder(user_dir).join(file_name(sequence))
}

pub fn baked_path(sequence: &str, user_dir: Option<&Path>) -> PathBuf {
    folder(user_dir).join("baked").join(file_name(sequence))
}

fn is_one(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() == Some(1.0),
        _ => false,
    }
}

/// A live file's contents, or `None` when it is missing or not a version 1 live file.
pub fn read(file_path: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(file_path).ok()?;
    let Value::Object(mut data) = serde_json::from_str::<Value>(&text).ok()? else {
        return None;
    };
    // `version: true` equals 1 in Python
    if !data.get("version").is_some_and(is_one) || !data.get("sequence").is_some_and(Value::is_string) {
        return None;
    }
    for key in ["edits", "props"] {
        if !data.get(key).is_some_and(Value::is_object) {
            data.insert(key.into(), Value::Object(Map::new()));
        }
    }
    Some(data)
}

/// The `saved` time of the last live file baked (or installed) for this sequence, else 0.
pub fn baked_until(sequence: &str, user_dir: Option<&Path>) -> f64 {
    let Ok(text) = fs::read_to_string(baked_path(sequence, user_dir)) else {
        return 0.0;
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => m.get("saved").map_or(0.0, |v| to_float(v).unwrap_or(0.0)),
        _ => 0.0,
    }
}

/// Records that the live file's contents (up to its `saved` time) are in the playlist's files.
pub fn mark_baked(live: &Map<String, Value>, user_dir: Option<&Path>, how: &str) -> Result<()> {
    let sequence = live.get("sequence").and_then(Value::as_str).ok_or_else(|| Error::value("no sequence"))?;
    let target = baked_path(sequence, user_dir);
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let record = json!({"saved": live.get("saved").cloned().unwrap_or(json!(0)), "by": how, "at": at});
    let mut tmp = target.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, pyjson::dumps(&record))?;
    fs::rename(&tmp, &target)?;
    Ok(())
}

/// `os.path.samefile`, else the two absolute paths compared (`os.path.normcase` on Windows).
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(x), Ok(y)) => identical(a, b, &x, &y),
        _ => normcase(pytext::abspath(&pytext::path_text(a))) == normcase(pytext::abspath(&pytext::path_text(b))),
    }
}

#[cfg(unix)]
fn identical(_: &Path, _: &Path, x: &fs::Metadata, y: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    x.dev() == y.dev() && x.ino() == y.ino()
}

// Windows: the file's volume and index need unstable APIs; the canonical paths name the same file.
#[cfg(not(unix))]
fn identical(a: &Path, b: &Path, _: &fs::Metadata, _: &fs::Metadata) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => normcase(x.to_string_lossy().into_owned()) == normcase(y.to_string_lossy().into_owned()),
        _ => false,
    }
}

#[cfg(windows)]
fn normcase(path: String) -> String {
    path.replace('/', "\\").to_lowercase()
}

#[cfg(not(windows))]
fn normcase(path: String) -> String {
    path
}

/// The live file for this playlist, or `None` (another playlist's, or everything in it already baked).
pub fn for_playlist(
    playlist_path: &Path,
    sequence: &str,
    user_dir: Option<&Path>,
    include_baked: bool,
) -> Result<Option<Map<String, Value>>> {
    let Some(live) = read(&path(sequence, user_dir)) else {
        return Ok(None);
    };
    if live.get("sequence").and_then(Value::as_str) != Some(sequence) {
        return Ok(None);
    }
    if let Some(source) = live.get("source").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        let source = Path::new(source);
        if source.exists() && !same_file(source, playlist_path) {
            return Ok(None);
        }
    }
    if !include_baked {
        let saved = match live.get("saved") {
            None => 0.0,
            Some(v) if !truthy(v) => 0.0,
            Some(v) => to_float(v)?,
        };
        if saved <= baked_until(sequence, user_dir) {
            return Ok(None);
        }
    }
    Ok(Some(live))
}

/// A short description of what a live file holds.
pub fn summary(live: &Map<String, Value>) -> Result<Value> {
    let empty = Value::Object(Map::new());
    let edits = live.get("edits").unwrap_or(&empty).as_object().ok_or_else(|| Error::value("edits is not a table"))?;
    let props = live.get("props").unwrap_or(&empty).as_object().ok_or_else(|| Error::value("props is not a table"))?;
    let is_reset = |v: &Value| v.as_object().is_some_and(|m| m.get("reset").is_some_and(truthy));
    let sorted = |mut keys: Vec<String>| {
        keys.sort();
        Value::from(keys)
    };
    let views = edits.iter().filter(|(_, v)| v.is_object() && !is_reset(v)).map(|(k, _)| k.clone()).collect();
    let resets = edits.iter().filter(|(_, v)| is_reset(v)).map(|(k, _)| k.clone()).collect();
    let other_props = props.keys().filter(|k| !matches!(k.as_str(), "order" | "use" | "parks")).cloned().collect();
    let parks = props.get("parks").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
    Ok(json!({
        "saved": live.get("saved").cloned().unwrap_or(Value::Null),
        "views": sorted(views),
        "resets": sorted(resets),
        "props": sorted(other_props),
        "order": props.get("order").is_some_and(Value::is_array),
        "parks": sorted(parks),
        "use": props.get("use").and_then(Value::as_object).is_some_and(|m| !m.is_empty()),
    }))
}

/// Every live file in the folder, as (path, contents).
pub fn list_all(user_dir: Option<&Path>) -> Vec<(PathBuf, Map<String, Value>)> {
    let dir = folder(user_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
        .into_iter()
        .filter(|n| n.ends_with(".json"))
        .filter_map(|n| {
            let p = dir.join(n);
            read(&p).map(|live| (p, live))
        })
        .collect()
}
