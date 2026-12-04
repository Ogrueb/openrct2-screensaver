//! File helpers with the semantics the tools rely on: atomic JSON writes, `shutil.copy2`, `shutil.copytree`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use parkdata::pyjson;
use serde_json::Value;

use crate::error::Result;

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A file beside `path` that does not exist yet: `<name>.<unique>.tmp` opened for writing.
fn temp_beside(path: &Path, prefix: &str) -> std::io::Result<(fs::File, PathBuf)> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let stem = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let candidate = dir.join(format!("{prefix}{stem}.{:x}{:x}{:x}.tmp", std::process::id(), nanos, n));
        match fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => return Ok((file, candidate)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// The text `json.dump` writes, with `indent` for `indent=n`.
pub fn json_text(data: &Value, indent: Option<usize>) -> String {
    match indent {
        Some(n) => pyjson::dumps_indent(data, n),
        None => pyjson::dumps(data),
    }
}

/// Writes JSON beside the file and renames it over, so a reader never sees half a file; a refused rename
/// (a reader has the file open) is tried again for up to `wait`; the temporary file never stays behind.
pub fn write_json_atomic(path: &Path, data: &Value, indent: Option<usize>, wait: Duration) -> Result<()> {
    let (mut file, tmp) = temp_beside(path, "")?;
    let outcome = (|| -> Result<()> {
        file.write_all(json_text(data, indent).as_bytes())?;
        drop(file);
        let deadline = Instant::now() + wait;
        loop {
            match fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e.into()),
            }
        }
    })();
    if outcome.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    outcome
}

/// Writes JSON beside the file and renames it over, as `update_plugin_store` does (no retry).
pub fn replace_json(path: &Path, data: &Value) -> Result<()> {
    write_json_atomic(path, data, None, Duration::ZERO)
}

/// `shutil.copy2`: the contents and the modification time.
pub fn copy2(from: &Path, to: &Path) -> std::io::Result<()> {
    let target = if to.is_dir() { to.join(from.file_name().unwrap_or_default()) } else { to.to_path_buf() };
    fs::copy(from, &target)?;
    if let Ok(modified) = fs::metadata(from).and_then(|m| m.modified()) {
        if let Ok(file) = fs::OpenOptions::new().write(true).open(&target) {
            let _ = file.set_modified(modified);
        }
    }
    Ok(())
}

/// `shutil.copytree` into a folder that does not exist yet.
pub fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            copy2(&entry.path(), &target)?;
        }
    }
    Ok(())
}

/// The text of a file read as UTF-8 (a bad byte is an error, as Python's `open(..., encoding="utf-8")`).
pub fn read_utf8(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    String::from_utf8(bytes).map_err(|e| crate::Error::value(format!("'utf-8' codec can't decode: {e}")))
}

/// A JSON document, or `None` when the file is missing or not JSON.
pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// The project's plugin file and icons folder.
pub fn plugin_file() -> Option<PathBuf> {
    parkdata::root::project_root().map(|r| r.join("plugin").join("dist").join("rct-screensaver.js"))
}

pub fn icons_dir() -> Option<PathBuf> {
    parkdata::root::project_root().map(|r| r.join("plugin").join("icons"))
}

/// The program the game runs for its builds: this tool's command line.
pub fn tool_program() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    if exe.file_stem().is_some_and(|s| s == "livetasks-driver") {
        return exe.with_file_name("livetasks-cli");
    }
    exe
}
