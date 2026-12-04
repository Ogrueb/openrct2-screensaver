//! Python's string and path behaviours that differ from Rust's standard library.

use std::path::{Path, PathBuf};

/// `str.isspace` for one character: Unicode White_Space plus the separators U+001C to U+001F.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()` with no argument.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// A character of `\w` in a Python 3 `str` pattern.
pub fn is_word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// `str.isdigit` (approximated by Unicode numeric characters other than letters-as-numbers).
pub fn is_digit_str(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || (c.is_numeric() && !c.is_alphabetic()))
}

/// `os.path.basename`.
pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}

/// `os.path.splitext`: the extension starts at the last dot, but leading dots belong to the name.
pub fn splitext(path: &str) -> (&str, &str) {
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    let name = &path[name_start..];
    let lead = name.len() - name.trim_start_matches('.').len();
    match name[lead..].rfind('.') {
        Some(i) => path.split_at(name_start + lead + i),
        None => (path, ""),
    }
}

/// `os.path.normpath` on a POSIX path.
pub fn normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let initial = if path.starts_with("//") && !path.starts_with("///") {
        2
    } else {
        usize::from(path.starts_with('/'))
    };
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part != ".." || (initial == 0 && out.is_empty()) || out.last() == Some(&"..") {
            out.push(part);
        } else if !out.is_empty() {
            out.pop();
        }
    }
    let joined = format!("{}{}", "/".repeat(initial), out.join("/"));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// `os.path.abspath`.
pub fn abspath(path: &str) -> String {
    if path.starts_with('/') {
        return normpath(path);
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    normpath(&format!("{}/{}", cwd.display(), path))
}

/// A path as the text Python would show.
pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `os.path.join(a, b)` on text.
pub fn join(a: &str, b: &str) -> String {
    path_text(&PathBuf::from(a).join(b))
}

/// `a // b` for integers, flooring toward negative infinity.
pub fn floor_div(a: i64, b: i64) -> i64 {
    let q = a.wrapping_div(b);
    if (a % b != 0) && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

/// The word with its first character upper-cased (`w[:1].upper() + w[1:]`).
pub fn capitalize_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
