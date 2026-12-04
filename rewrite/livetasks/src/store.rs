//! The game's plugin storage (`plugin.store.json`): what an install reads from it and writes back.

use std::fs;
use std::path::Path;

use pipeline::build::Built;
use serde_json::{Map, Value};

use crate::clock::now_ms;
use crate::error::{Error, Result};
use crate::fsutil::{copy2, replace_json};

/// The plugin's shared-storage namespace.
pub const NAMESPACE: &str = "RCTScreensaver";

/// The storage as an object; a missing or empty file is an empty one.
pub fn read_store(store_path: &Path) -> Result<Map<String, Value>> {
    if !store_path.exists() {
        return Ok(Map::new());
    }
    let bytes = fs::read(store_path)?;
    let text = String::from_utf8(bytes).map_err(|e| Error::value(e.to_string()))?;
    if parkdata::pytext::strip(&text).is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&text)? {
        Value::Object(store) => Ok(store),
        _ => Err(Error::value(format!("{} is not a JSON object; not modifying it", store_path.display()))),
    }
}

/// What an install tells the storage about the build.
pub struct StoreUpdate<'a> {
    pub name: &'a str,
    /// The plugin's playlist; `None` for a stock layout.
    pub playlist: Option<&'a Value>,
    pub source: Option<&'a str>,
    pub title_music: &'a str,
}

impl<'a> From<&'a Built> for StoreUpdate<'a> {
    fn from(built: &'a Built) -> Self {
        StoreUpdate { name: &built.name, playlist: built.playlist.as_ref(), source: Some(&built.source), title_music: &built.title_music }
    }
}

fn table_of<'a>(map: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Map<String, Value>> {
    map.get_mut(key).and_then(Value::as_object_mut)
}

/// Sets (plugin layout) or clears (stock layout, same sequence) the plugin's playlist, drops the editor's
/// views that were pulled into the playlist's views file (and its properties, with `props_pulled`), stamps the
/// install time, sets the camera log and the title music, and leaves every other plugin's data alone. The
/// previous file stays as `.bak`.
pub fn update_plugin_store(
    store_path: &Path,
    result: &StoreUpdate<'_>,
    pulled: &[(String, bool)],
    camera_log: bool,
    props_pulled: bool,
) -> Result<()> {
    let mut store = read_store(store_path)?;
    if store_path.exists() {
        copy2(store_path, Path::new(&format!("{}.bak", store_path.display())))?;
    }
    let mut ours = match store.get(NAMESPACE) {
        Some(Value::Object(o)) => o.clone(),
        _ => Map::new(),
    };
    if let Some(playlist) = result.playlist {
        let mut entry = playlist.as_object().cloned().ok_or_else(|| Error::value("the playlist is not a table"))?;
        entry.insert("installed".into(), Value::from(now_ms()));
        if let Some(source) = result.source.filter(|s| !s.is_empty()) {
            entry.insert("source".into(), Value::from(source));
        }
        ours.insert("playlist".into(), Value::Object(entry));
    } else if ours.get("playlist").and_then(|p| p.get("sequence")).and_then(Value::as_str) == Some(result.name) {
        ours.shift_remove("playlist");
    }
    if let Some(edits) = table_of(&mut ours, "edits") {
        for (key, _) in pulled {
            edits.shift_remove(key);
        }
    }
    // the edits the game's last build took in: an install takes in every edit it leaves in the storage too
    let built = ours.get("edits").and_then(Value::as_object).cloned().unwrap_or_default();
    ours.insert("builtEdits".into(), Value::Object(built));
    if props_pulled {
        if let Some(props) = table_of(&mut ours, "playlistProps") {
            props.shift_remove(result.name);
        }
    }
    if !ours.contains_key("settings") {
        ours.insert("settings".into(), Value::Object(Map::new()));
    }
    if let Some(settings) = table_of(&mut ours, "settings") {
        settings.insert("cameraLog".into(), Value::Bool(camera_log));
        settings.insert("titleMusic".into(), Value::from(result.title_music));
    }
    store.insert(NAMESPACE.to_owned(), Value::Object(ours));
    replace_json(store_path, &Value::Object(store))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_store_keeps_other_plugins_and_clears_a_stock_install() {
        let dir = std::env::temp_dir().join(format!("livetasks-store-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plugin.store.json");
        let before = json!({"Other": {"x": 1}, "RCTScreensaver": {"playlist": {"sequence": "A"}, "edits": {"k": {"reset": true}}}});
        fs::write(&path, before.to_string()).unwrap();
        let update = StoreUpdate { name: "A", playlist: None, source: None, title_music: "ride" };
        update_plugin_store(&path, &update, &[("k".to_owned(), true)], true, false).unwrap();
        let after = read_store(&path).unwrap();
        assert_eq!(after["Other"], json!({"x": 1}));
        let ours = &after[NAMESPACE];
        assert!(ours.get("playlist").is_none());
        assert_eq!(ours["builtEdits"], json!({}));
        assert_eq!(ours["settings"], json!({"cameraLog": true, "titleMusic": "ride"}));
        assert!(dir.join("plugin.store.json.bak").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_store_that_is_no_object_is_refused() {
        let dir = std::env::temp_dir().join(format!("livetasks-bad-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.json");
        fs::write(&path, "[1]").unwrap();
        assert!(read_store(&path).is_err());
        fs::write(&path, "  \n").unwrap();
        assert!(read_store(&path).unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
