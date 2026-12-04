//! Small path and text helpers shared by the importer and the bundles (some stand in for mksequence's).

use std::fs;
use std::path::{Path, PathBuf};

use parkdata::pytext;
use sha2::{Digest, Sha256};

/// A file name for a generated playlist or park folder: lower-case letters and digits, dashes between.
pub fn slug(text: &str) -> String {
    let lower = text.to_lowercase();
    let mut out = String::new();
    let mut gap = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    let cut: String = out.chars().take(40).collect();
    let cut = cut.trim_end_matches('-');
    if cut.is_empty() {
        "park".to_owned()
    } else {
        cut.to_owned()
    }
}

/// The views file that sits beside a playlist.
pub fn edits_path(playlist: &str) -> String {
    format!("{}.views.json", pytext::splitext(playlist).0)
}

/// OpenRCT2's own user folder.
pub fn default_user_dir() -> PathBuf {
    parkdata::userdata::openrct2_dir()
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    Ok(sha256_hex(&fs::read(path)?))
}

/// `os.path.relpath(path, start)` on POSIX.
pub fn relpath(path: &str, start: &str) -> String {
    let (path, start) = (pytext::abspath(path), pytext::abspath(start));
    let parts = |s: &str| s.split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (p, s) = (parts(&path), parts(&start));
    let common = p.iter().zip(&s).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_owned(); s.len() - common];
    out.extend(p[common..].iter().cloned());
    if out.is_empty() {
        ".".to_owned()
    } else {
        out.join("/")
    }
}

/// One folder of a walk: its path and the names of the files in it.
pub struct Level {
    pub top: PathBuf,
    pub files: Vec<String>,
}

/// `os.walk(root)` top-down in the order the folder lists its entries (not sorted); symlinked folders are
/// listed but not entered; `skip` names a folder directly under `root` that is left out.
pub fn walk(root: &Path, skip: Option<&str>) -> Vec<Level> {
    let mut out = Vec::new();
    walk_into(root, root, skip, &mut out);
    out
}

fn walk_into(root: &Path, top: &Path, skip: Option<&str>, out: &mut Vec<Level>) {
    let Ok(entries) = fs::read_dir(top) else {
        return;
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            dirs.push(name);
        } else {
            files.push(name);
        }
    }
    out.push(Level { top: top.to_path_buf(), files });
    for d in dirs {
        if top == root && skip == Some(d.as_str()) {
            continue;
        }
        let full = top.join(&d);
        let linked = fs::symlink_metadata(&full).map(|m| m.file_type().is_symlink()).unwrap_or(false);
        if !linked {
            walk_into(root, &full, skip, out);
        }
    }
}

/// Python's `str.rstrip()` over Latin-1 characters.
pub fn rstrip_latin1(text: &str) -> &str {
    text.trim_end_matches(|c| matches!(c, '\t'..='\r' | '\u{1c}'..='\u{1f}' | ' ' | '\u{85}' | '\u{a0}'))
}
