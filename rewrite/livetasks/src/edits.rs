//! The view editor's edits and properties, pulled from the game's storage or its live file into the playlist's files.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use parkdata::pytext;
use parkdata::pyval::py_eq;
use pipeline::edits::{edits_path, load_edits, park_key, pinned, save_edits, Edits};
use pipeline::props::{apply_props, playlist_name, reorder_parks};
use pipeline::settings::parse_playlist;
use pipeline::Table;
use serde_json::{json, Value};

use crate::error::{Error, Result};
use crate::fsutil::copy2;
use crate::store::{read_store, NAMESPACE};

/// The plugin's names for the playlist properties, in the order they are reported.
const PROP_KEYS: [&str; 7] = ["inertia", "panChanges", "changeHold", "arriveHold", "returnHold", "titleMusic", "titles"];

fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(parkdata::pyval::truthy)
}

/// Moves the views the plugin's editor saved for this playlist's parks (from its storage) into
/// `<playlist>.views.json`; returns the `(key, reset)` pairs, which an install removes from the storage.
pub fn pull_edits(playlist_path: &str, store_path: &Path) -> Result<Vec<(String, bool)>> {
    let store = read_store(store_path)?;
    let stored = store.get(NAMESPACE).and_then(Value::as_object).and_then(|ours| ours.get("edits"));
    match stored {
        Some(Value::Object(edits)) => merge_edits(playlist_path, Some(edits)),
        Some(other) if parkdata::pyval::truthy(other) => Err(Error::value("the stored edits are not a table")),
        _ => merge_edits(playlist_path, None),
    }
}

/// Writes the editor's edits (by park key, as the plugin saves them) of this playlist's parks into
/// `<playlist>.views.json`; returns the `(key, reset)` pairs, sorted.
pub fn merge_edits(playlist_path: &str, stored: Option<&Table>) -> Result<Vec<(String, bool)>> {
    let playlist = parse_playlist(&parkdata::pytext::read_file(playlist_path)?)?;
    let parks = match playlist.get("park") {
        None => Vec::new(),
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return Err(Error::value("park is not a list")),
    };
    let mut keys = HashSet::new();
    for entry in &parks {
        keys.insert(park_key(entry.as_object().ok_or_else(|| Error::value("a park is a table"))?)?);
    }
    let mut moved = Table::new();
    for (k, v) in stored.into_iter().flatten() {
        if keys.contains(k) && v.is_object() {
            // an edit that pins nothing (generated views carried over unchanged) counts as a reset
            let keep = truthy(v.get("reset")) || pinned(v)?;
            moved.insert(k.clone(), if keep { v.clone() } else { json!({"reset": true}) });
        }
    }
    if !moved.is_empty() {
        let path = edits_path(playlist_path);
        let mut edits = load_edits(Path::new(&path))?;
        let is_reset = |v: &Value| truthy(v.get("reset"));
        let dropped: Edits = moved.iter().filter(|(k, v)| is_reset(v) && edits.contains_key(*k)).map(|(k, _)| (k.clone(), edits[k].clone())).collect();
        if !dropped.is_empty() {
            let backup = format!("{}.bak.json", pytext::splitext(&path).0);
            let mut kept = load_edits(Path::new(&backup))?;
            kept.extend(dropped);
            save_edits(Path::new(&backup), &kept)?;
        }
        edits.extend(moved.iter().filter(|(_, v)| !is_reset(v)).map(|(k, v)| (k.clone(), v.clone())));
        let remaining: Edits = edits.into_iter().filter(|(k, _)| !moved.get(k).is_some_and(is_reset)).collect();
        save_edits(Path::new(&path), &remaining)?;
    }
    let mut pairs: Vec<(String, bool)> = moved.iter().map(|(k, v)| (k.clone(), truthy(v.get("reset")))).collect();
    pairs.sort();
    Ok(pairs)
}

/// Moves the editor's playlist properties and park order for this playlist from the storage into the playlist
/// file; returns whether the storage had an entry for it and the names of what changed.
pub fn pull_props(playlist_path: &str, store_path: &Path) -> Result<(bool, Vec<String>)> {
    let playlist = parse_playlist(&parkdata::pytext::read_file(playlist_path)?)?;
    let name = playlist_name(playlist_path, Some(&playlist))?;
    let store = read_store(store_path)?;
    let props = store
        .get(NAMESPACE)
        .and_then(Value::as_object)
        .and_then(|ours| ours.get("playlistProps"))
        .filter(|p| parkdata::pyval::truthy(p))
        .and_then(|p| p.get(&name));
    match props {
        Some(Value::Object(props)) => Ok((true, write_props(playlist_path, props)?)),
        _ => Ok((false, Vec::new())),
    }
}

/// Writes the editor's playlist properties and park order into the playlist file (comments kept where the
/// TOML writer can; the old file in `<playlist>.bak`); returns the names of what changed.
pub fn write_props(playlist_path: &str, props: &Table) -> Result<Vec<String>> {
    let raw_bytes = parkdata::pytext::read_file(playlist_path)?;
    let raw = String::from_utf8(raw_bytes).map_err(|e| Error::value(e.to_string()))?;
    let playlist = parse_playlist(raw.as_bytes())?;
    let data = apply_props(&playlist, props)?;
    if data == playlist || py_eq(&Value::Object(data.clone()), &Value::Object(playlist.clone())) {
        return Ok(Vec::new());
    }
    // the entries in their new order as they stand in the file: the text moves those, then takes the ticks
    let ordered: Option<Value> = match props.get("order") {
        Some(Value::Array(_)) => apply_props(&playlist, &Table::from_iter([("order".to_owned(), props["order"].clone())]))?.get("park").cloned(),
        _ => playlist.get("park").cloned(),
    };
    let uses = |v: Option<&Value>| -> Vec<Value> {
        v.and_then(Value::as_array).map(|a| a.iter().map(|e| e.get("use").cloned().unwrap_or(Value::Bool(true))).collect()).unwrap_or_default()
    };
    let used = uses(data.get("park")) != uses(ordered.as_ref());
    let moved = match (&ordered, playlist.get("park")) {
        (Some(a), Some(b)) => !py_eq(a, b),
        (None, None) => false,
        _ => true,
    };
    let mut changed: Vec<String> = PROP_KEYS.iter().filter(|k| props.contains_key(**k)).map(|k| (*k).to_owned()).collect();
    if let Some(Value::Object(generation)) = props.get("generation").filter(|g| parkdata::pyval::truthy(g)) {
        let mut names: Vec<&str> = generation.keys().map(String::as_str).collect();
        names.sort_unstable();
        changed.push(format!("generation {}", names.join(", ")));
    }
    if moved {
        changed.push("park order".to_owned());
    }
    if used {
        changed.push("parks in use".to_owned());
    }
    let text = if moved {
        let parks = ordered.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
        reorder_parks(&raw, &parks)
    } else {
        Some(raw.clone())
    };
    let value = Value::Object(data);
    let patched = match &text {
        Some(t) => textkit::tomlwrite::patch(t, &value)?.filter(|p| !p.is_empty()),
        None => None,
    };
    let out = match patched {
        Some(p) => p,
        None => textkit::tomlwrite::dumps(&value, "")?,
    };
    copy2(Path::new(playlist_path), Path::new(&format!("{playlist_path}.bak")))?;
    fs::write(playlist_path, out)?;
    Ok(changed)
}
