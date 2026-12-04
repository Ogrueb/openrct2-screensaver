//! Python's string and path behaviours that differ from Rust's standard library.

use std::path::Path;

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

/// `os.path.basename` (this platform's).
pub fn basename(path: &str) -> &str {
    crate::ospath::host::basename(path)
}

/// `os.path.dirname` (this platform's).
pub fn dirname(path: &str) -> String {
    crate::ospath::host::dirname(path)
}

/// `os.path.splitext`: the extension starts at the last dot, but leading dots belong to the name.
pub fn splitext(path: &str) -> (&str, &str) {
    crate::ospath::host::splitext(path)
}

/// `os.path.normpath` (this platform's).
pub fn normpath(path: &str) -> String {
    crate::ospath::host::normpath(path)
}

/// `os.path.abspath`.
pub fn abspath(path: &str) -> String {
    crate::ospath::abspath(path)
}

/// `os.path.relpath(path, start)` (this platform's); `None` where Python raises ValueError (another drive).
pub fn relpath(path: &str, start: &str) -> Option<String> {
    crate::ospath::relpath(path, start)
}

/// `os.path.normcase` (this platform's: lower case with backslashes on Windows, unchanged elsewhere).
pub fn normcase(path: &str) -> String {
    crate::ospath::host::normcase(path)
}

/// `text.replace(os.sep, "/")`: a path with this platform's separators written with forward slashes.
pub fn to_slash(text: &str) -> String {
    if crate::ospath::host::SEP == '/' {
        text.to_owned()
    } else {
        text.replace(crate::ospath::host::SEP, "/")
    }
}

/// A path as the text Python would show.
pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `os.path.join(a, b)` on text.
pub fn join(a: &str, b: &str) -> String {
    crate::ospath::host::join(a, b)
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

/// An OS error as Python words it for a file: `[Errno 2] No such file or directory: 'path'`, so a message
/// names the file the way the Python tools' did. Errors without an OS code keep their text.
pub fn file_error(e: std::io::Error, path: &Path) -> std::io::Error {
    match e.raw_os_error() {
        Some(code) => {
            let full = e.to_string();
            let msg = full.split(" (os error").next().unwrap_or("");
            std::io::Error::new(e.kind(), format!("[Errno {code}] {msg}: '{}'", path_text(path)))
        }
        None => e,
    }
}

/// `fs::read` with a failure that names the file (see `file_error`).
pub fn read_file(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let path = path.as_ref();
    std::fs::read(path).map_err(|e| file_error(e, path))
}

/// `fs::File::open` with a failure that names the file (see `file_error`).
pub fn open_file(path: impl AsRef<Path>) -> std::io::Result<std::fs::File> {
    let path = path.as_ref();
    std::fs::File::open(path).map_err(|e| file_error(e, path))
}
