//! Installing a build into OpenRCT2's user folder.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use parkdata::companions::{metadata, FILE_PREFIX};
use parkdata::pytext::{basename, path_text};
use pipeline::build::Built;

use crate::error::Result;
use crate::fsutil::{copy2, copy_tree, icons_dir, plugin_file};
use crate::registry::register_generator;
use crate::store::{update_plugin_store, StoreUpdate};

fn show(path: &Path) -> String {
    path_text(path)
}

/// Puts the build's companion plugins in the user plugin folder, replacing the ones installed before (only the
/// generated files). Returns the steps and the file names that are new or differ from before, which the game
/// takes in only at its next start.
pub fn install_companions(result: &Built, user_dir: &Path) -> Result<(Vec<String>, BTreeSet<String>)> {
    let plugin_dir = user_dir.join("plugin");
    let mut before: HashMap<String, Vec<u8>> = HashMap::new();
    if plugin_dir.is_dir() {
        for old in fs::read_dir(&plugin_dir)? {
            let name = old?.file_name().to_string_lossy().into_owned();
            if name.starts_with(FILE_PREFIX) && name.ends_with(".js") {
                before.insert(name.clone(), fs::read(plugin_dir.join(&name))?);
                fs::remove_file(plugin_dir.join(&name))?;
            }
        }
    }
    let mut steps = Vec::new();
    let mut changed = BTreeSet::new();
    for written in &result.companions {
        fs::create_dir_all(&plugin_dir)?;
        let dest = plugin_dir.join(&written.file);
        copy2(&Path::new(&result.companion_dir).join(&written.file), &dest)?;
        if before.get(&written.file) != Some(&fs::read(&dest)?) {
            changed.insert(written.file.clone());
        }
        steps.push(format!("companion {} -> {}", written.meta.name, show(&dest)));
    }
    Ok((steps, changed))
}

/// Installs a build: the sequence, the plugin's storage, the generator registration, the plugin and its icons,
/// the companions. Returns the steps taken (and warnings) in order.
pub fn install(result: &Built, user_dir: &Path, pulled: &[(String, bool)], camera_log: bool, props_pulled: bool) -> Result<Vec<String>> {
    let mut steps = Vec::new();
    let target = user_dir.join("sequence").join(&result.name);
    if target.is_dir() {
        fs::remove_dir_all(&target)?;
    }
    copy_tree(Path::new(&result.dir), &target)?;
    steps.push(format!("sequence -> {}", show(&target)));
    let store_path = user_dir.join("plugin.store.json");
    update_plugin_store(&store_path, &StoreUpdate::from(result), pulled, camera_log, props_pulled)?;
    steps.push(format!("{}{}", if result.playlist.is_some() { "playlist -> " } else { "cleared playlist in " }, show(&store_path)));
    if result.playlist.is_some() && !result.source.is_empty() {
        steps.push(format!("generator -> {}", register_generator(user_dir, &result.name, &result.source)?));
    }
    match plugin_file().filter(|p| p.exists()) {
        Some(plugin) => {
            fs::create_dir_all(user_dir.join("plugin"))?;
            let dest = user_dir.join("plugin").join(plugin.file_name().unwrap_or_default());
            copy2(&plugin, &dest)?;
            steps.push(format!("plugin -> {}", show(&dest)));
            // the screensaver mode's icons, read by the engine's overlay; only this folder of ours is replaced
            if let Some(icons) = icons_dir().filter(|d| d.is_dir()) {
                let target = user_dir.join("plugin").join("rct-screensaver").join("icons");
                if target.is_dir() {
                    fs::remove_dir_all(&target)?;
                }
                copy_tree(&icons, &target)?;
                steps.push(format!("icons -> {}", show(&target)));
            }
        }
        None if result.layout == pipeline::Layout::Plugin => {
            steps.push("plugin not built (plugin/dist/rct-screensaver.js missing); install it separately".to_owned());
        }
        None => {}
    }
    steps.extend(install_companions(result, user_dir)?.0);
    // an intransient companion that is also installed as a plugin of its own runs on the title screen by itself too
    let names: BTreeSet<&str> =
        result.companions.iter().filter(|w| w.meta.kind.as_deref() == Some("intransient")).map(|w| w.meta.name.as_str()).collect();
    let plugin_dir = user_dir.join("plugin");
    if !names.is_empty() && plugin_dir.is_dir() {
        let mut others: Vec<String> = fs::read_dir(&plugin_dir)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        others.sort();
        for other in others {
            if !other.ends_with(".js") || other.starts_with(FILE_PREFIX) {
                continue;
            }
            let Ok(bytes) = fs::read(plugin_dir.join(&other)) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let code = text.strip_prefix('\u{feff}').unwrap_or(&text);
            let Ok(meta) = metadata(code, &other) else { continue };
            if names.contains(meta.name.as_str()) {
                steps.push(format!(
                    "warning: {} is also installed as {}, so it runs twice on its parks; remove that file or set companions = [] on those parks",
                    meta.name,
                    basename(&other)
                ));
            }
        }
    }
    Ok(steps)
}

/// A build's result as the install takes it: the object `build` returns or `<name>.result.json` holds (with
/// `dir` and `companionDir` added). The parks are not part of it.
pub fn built_from_result(result: &serde_json::Value) -> Result<Built> {
    use crate::error::Error;
    use parkdata::companions::{Meta, Written};
    use serde_json::Value;

    let text = |key: &str| result.get(key).and_then(Value::as_str).map(str::to_owned);
    let layout = text("layout").and_then(|l| pipeline::Layout::parse(&l)).ok_or_else(|| Error::value("a result has a layout"))?;
    let mut companions = Vec::new();
    for item in result.get("companions").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let [file, meta, parks] = item.as_array().map_or(&[][..], Vec::as_slice) else {
            return Err(Error::value("a companion is [file, meta, parks]"));
        };
        let field = |k: &str| meta.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        companions.push(Written {
            file: file.as_str().unwrap_or_default().to_owned(),
            meta: Meta {
                name: field("name"),
                version: field("version"),
                kind: meta.get("type").and_then(Value::as_str).map(str::to_owned),
                target_api_version: meta.get("targetApiVersion").and_then(Value::as_i64),
            },
            parks: parks.as_array().map_or_else(Vec::new, |p| p.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
        });
    }
    Ok(Built {
        name: text("name").ok_or_else(|| Error::value("a result has a name"))?,
        layout,
        dir: text("dir").unwrap_or_default(),
        parks: Vec::new(),
        playlist: result.get("playlist").filter(|p| !p.is_null()).cloned(),
        title_music: text("titleMusic").unwrap_or_else(|| "keep".to_owned()),
        companion_dir: text("companionDir").unwrap_or_default(),
        companions,
        source: text("source").unwrap_or_default(),
        live: None,
    })
}
