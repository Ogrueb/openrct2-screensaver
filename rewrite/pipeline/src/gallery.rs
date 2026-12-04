//! The game's park gallery: the folders it lists and another copy of a park file that is gone.

use std::fs;
use std::path::{Path, PathBuf};

use parkdata::pytext;

/// The gallery folders: the user directory's `gallery`, then the folders added to it (`config.ini`'s
/// `file_browser_gallery_folders`, separated by `|`), those that exist.
pub fn gallery_folders(user_dir: &Path) -> Vec<PathBuf> {
    let mut folders = vec![user_dir.join("gallery")];
    if let Ok(bytes) = fs::read(user_dir.join("config.ini")) {
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n").replace('\r', "\n");
        for line in text.split_inclusive('\n') {
            let (key, value) = line.split_once('=').unwrap_or((line, ""));
            if pytext::strip(key) != "file_browser_gallery_folders" {
                continue;
            }
            let mut value = pytext::strip(value).to_owned();
            let quoted = value.chars().count() >= 2 && value.starts_with('"') && value.ends_with('"');
            if quoted {
                value = value[1..value.len() - 1].replace("\\\\", "\\");
            }
            folders.extend(value.split('|').map(pytext::strip).filter(|p| !p.is_empty()).map(PathBuf::from));
        }
    }
    folders.into_iter().filter(|f| f.is_dir()).collect()
}

fn find_in(root: &Path, want: &str) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in fs::read_dir(root).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            dirs.push((name, entry.file_type().is_ok_and(|t| t.is_symlink())));
        } else {
            files.push(name);
        }
    }
    files.sort();
    if let Some(name) = files.iter().find(|n| n.to_lowercase() == want) {
        return Some(root.join(name));
    }
    dirs.sort();
    // a symlinked folder is listed but not entered, as a directory walk does
    dirs.iter().filter(|(_, link)| !link).find_map(|(name, _)| find_in(&root.join(name), want))
}

/// Another copy of a park file that is gone, in the gallery's folders (subfolders included): the first file
/// of the same name, the folders in their order. The file itself is gone, so its name is all there is to go by.
pub fn gallery_copy(file: &str, folders: &[PathBuf]) -> Option<String> {
    let want = pytext::basename(file).to_lowercase();
    folders.iter().find_map(|folder| find_in(folder, &want)).map(|p| pytext::path_text(&p))
}
