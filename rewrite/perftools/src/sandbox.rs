//! A sandbox user folder for one cell of a run.

use std::fs;
use std::path::{Path, PathBuf};


use parkdata::{pytext, pyval};
use serde_json::{json, Value};

use crate::error::{Error, Result};
use crate::generator;
use crate::ini::patch_ini;
use crate::suite::Cell;

/// A directory link the game follows: a junction on Windows (needs no rights), else a symlink. `false` when
/// the target is not a folder.
pub fn link_dir(link: &Path, target: &Path) -> Result<bool> {
    if !target.is_dir() {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        let status = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .creation_flags(crate::NO_WINDOW)
            .output()?
            .status;
        if !status.success() {
            return Err(Error::value("mklink failed"));
        }
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, link)?;
    Ok(true)
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

fn unlink_inside(folder: &Path) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if is_link(&path) {
            // a link goes as a link, never followed into the real folder
            if cfg!(windows) {
                fs::remove_dir(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        } else if path.is_dir() {
            unlink_inside(&path)?;
        }
    }
    Ok(())
}

/// Removes a sandbox; a link inside it is removed as a link.
pub fn remove_tree(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    unlink_inside(path)?;
    fs::remove_dir_all(path)?;
    Ok(())
}

fn read_ini(path: &Path) -> String {
    match fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            text.strip_prefix('\u{feff}').map_or(text.clone(), str::to_owned)
        }
        Err(_) => String::new(),
    }
}

/// Makes the cell's user folder under `cell_dir`: the user's config.ini with the cell's settings, a link to the
/// object folder, the installed build, and the plugin's storage set for the benchmark.
pub fn make_sandbox(cell: &Cell, cell_dir: &Path, user_dir: &Path, result_json: Option<&Path>, dry_run: bool) -> Result<PathBuf> {
    let sandbox = cell_dir.join("user");
    fs::create_dir_all(&sandbox)?;
    let text = read_ini(&user_dir.join("config.ini"));
    fs::write(sandbox.join("config.ini"), patch_ini(&text, &cell.config))?;
    let objects = sandbox.join("object");
    if !objects.exists() {
        link_dir(&objects, &user_dir.join("object"))?;
    }
    if let (Some(result), false) = (result_json, dry_run) {
        let output = generator::mksequence().arg("--install-built").arg(result).arg("--user-dir").arg(&sandbox).arg("--force").output()?;
        if !output.status.success() {
            return Err(Error::value(format!("the generator's install failed: {}", String::from_utf8_lossy(&output.stderr).trim())));
        }
    }
    if cell.extra.get("companions") == Some(&Value::Bool(false)) {
        let plugins = sandbox.join("plugin");
        if plugins.is_dir() {
            for entry in fs::read_dir(&plugins)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("rct-screensaver-companion-") && name.ends_with(".js") {
                    fs::remove_file(entry.path())?;
                }
            }
        }
    }
    let store_path = sandbox.join("plugin.store.json");
    let mut store: Value = if store_path.exists() { serde_json::from_slice(&fs::read(&store_path)?)? } else { json!({}) };
    let top = store.as_object_mut().ok_or_else(|| Error::value("the plugin store is not an object"))?;
    let ours = top
        .entry("RCTScreensaver")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| Error::value("the plugin's storage is not an object"))?;
    let settings = ours
        .entry("settings")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| Error::value("the plugin's settings are not an object"))?;
    for (key, value) in [("bench", true), ("cameraLog", false), ("shuffle", false), ("debug", false)] {
        settings.insert(key.into(), Value::Bool(value));
    }
    if cell.extra.get("profiler").is_some_and(pyval::truthy) {
        let csv = pytext::abspath(&pytext::path_text(&cell_dir.join("profiler.csv")));
        settings.insert("profilerExport".into(), Value::String(csv));
    }
    for (key, value) in &cell.settings {
        settings.insert(key.clone(), value.clone());
    }
    pyval::remove(ours, "visits");
    pyval::remove(ours, "edits");
    fs::write(&store_path, parkdata::pyjson::dumps(&store))?;
    Ok(sandbox)
}

