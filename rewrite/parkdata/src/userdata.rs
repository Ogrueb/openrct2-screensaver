//! Where the screensaver keeps the user's own files.

use std::fs;
use std::path::{Path, PathBuf};

use crate::pytext;

/// The builds the game starts live under `<build folder>/live`; clearing leaves them alone.
pub const LIVE_BUILD: &str = "live";

/// `os.path.expanduser("~")`: USERPROFILE on Windows, HOME elsewhere, else the account's home folder.
fn home_dir() -> String {
    non_empty_var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "/root".into())
}

fn non_empty_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// OpenRCT2's user directory: Documents\OpenRCT2 on Windows (the known Documents folder, so folder
/// redirection counts, as OpenRCT2 does), Application Support on macOS, `$XDG_CONFIG_HOME/OpenRCT2` (else
/// `~/.config/OpenRCT2`) elsewhere.
pub fn openrct2_dir() -> PathBuf {
    if cfg!(windows) {
        let documents = dirs::document_dir().unwrap_or_else(|| PathBuf::from(home_dir()).join("Documents"));
        return documents.join("OpenRCT2");
    }
    if cfg!(target_os = "macos") {
        return PathBuf::from(home_dir()).join("Library").join("Application Support").join("OpenRCT2");
    }
    let config = non_empty_var("XDG_CONFIG_HOME")
        .unwrap_or_else(|| format!("{}/.config", home_dir().trim_end_matches('/')));
    PathBuf::from(config).join("OpenRCT2")
}

/// The screensaver's own folder: `RCT_SCREENSAVER_HOME`, else `screensaver` in OpenRCT2's user directory.
pub fn home() -> PathBuf {
    non_empty_var("RCT_SCREENSAVER_HOME").map_or_else(|| openrct2_dir().join("screensaver"), PathBuf::from)
}

pub fn playlists() -> PathBuf {
    home().join("playlists")
}

pub fn parks() -> PathBuf {
    home().join("parks")
}

/// Empties a build folder but keeps the game's live builds under it.
pub fn clear_build(folder: &Path) {
    if !folder.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == LIVE_BUILD {
            continue;
        }
        let path = entry.path();
        let is_real_dir = path.is_dir() && !fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(false);
        if is_real_dir {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

/// The path as the text Python would show.
pub fn text(path: &Path) -> String {
    pytext::path_text(path)
}
