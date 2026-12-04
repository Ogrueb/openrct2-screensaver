//! Display names for parks: from the saved name, the New Element Designs catalogue, a logo in the
//! download or the download's own file name.

use regex::Regex;

use super::archive::Archive;
use crate::error::Result;
use crate::nedesigns::Catalogue;
use crate::pytext::{self, is_space, is_word};

const SMALL_WORDS: [&str; 25] = [
    "a", "an", "and", "at", "by", "de", "del", "des", "du", "et", "for", "in", "la", "le", "no", "of", "on", "or", "sur",
    "the", "to", "versus", "vs", "von", "with",
];
const IMAGE_EXTENSIONS: [&str; 7] = [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".webp"];

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|_| unreachable!("fixed pattern {pattern}"))
}

/// Runs of whitespace collapsed to one space.
fn collapse_space(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if is_space(c) {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

/// A saved park name without OpenRCT2's formatting codes (`{RED}`, `{BLACK}`, ...).
pub fn clean_name(name: &str) -> String {
    let codes = regex(r"\{[A-Z0-9_]+(?::[^}]*)?\}");
    pytext::strip(&collapse_space(&codes.replace_all(name, ""))).to_owned()
}

/// Whether `needle` stands in `chars` at `at` as whole words.
fn word_at(chars: &[char], at: usize, needle: &[char]) -> bool {
    chars[at..].starts_with(needle)
        && (at == 0 || !is_word(chars[at - 1]))
        && chars.get(at + needle.len()).is_none_or(|c| !is_word(*c))
}

/// Whether a saved name is a working title: blank or only codes and symbols, a "Workbench" save, or a
/// blank map.
pub fn is_placeholder(name: &str) -> bool {
    let name = clean_name(name);
    let lower: Vec<char> = name.to_lowercase().chars().collect();
    let blank: Vec<char> = "blank map".chars().collect();
    !name.chars().any(is_word)
        || name.to_lowercase().contains("workbench")
        || (0..lower.len()).any(|i| word_at(&lower, i, &blank))
}

/// Lower-case letters and digits only.
pub fn alnum(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| is_word(*c) && *c != '_').collect()
}

fn split_dashes(stem: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = stem.char_indices().collect();
    let mut parts = Vec::new();
    let mut start = 0;
    for (k, &(i, c)) in chars.iter().enumerate() {
        if c != '-' {
            continue;
        }
        let before = k > 0 && chars[k - 1].1 == '_';
        let after = chars.get(k + 1).is_some_and(|n| n.1 == '_');
        if !(before && after) {
            parts.push(&stem[start..i]);
            start = i + 1;
        }
    }
    parts.push(&stem[start..]);
    parts
}

fn is_rct_word(part: &str) -> bool {
    let rest = part.strip_prefix('o').unwrap_or(part);
    rest.strip_prefix("rct").is_some_and(|tail| tail.chars().all(is_word))
}

/// A download's file name (`date-game-authors-title`) as (authors, title); authors are `None` when the
/// name does not follow that pattern.
pub fn slug_parts(path: &str, park_file: Option<&str>) -> (Option<Vec<String>>, String) {
    let stem = pytext::splitext(pytext::basename(path.trim_end_matches(['/', '\\']))).0;
    let mut parts = split_dashes(stem);
    let six = regex(r"^\d{6}$");
    if parts.len() >= 3 && six.is_match(parts[0]) && is_rct_word(parts[1]) {
        let mut split = parts.len() - 1;
        if let Some(file) = park_file.filter(|f| !f.is_empty()) {
            let own = alnum(pytext::splitext(pytext::basename(file)).0);
            for k in 3..parts.len() {
                let mut words = &parts[k..];
                while words.len() > 1 && pytext::is_digit_str(words[words.len() - 1]) {
                    words = &words[..words.len() - 1];
                }
                if own.contains(&alnum(&words.concat())) {
                    split = k;
                    break;
                }
            }
        }
        let authors = parts[2..split.max(2)]
            .iter()
            .filter(|a| !a.trim_matches('_').is_empty())
            .map(|a| pytext::strip(&a.replace('_', " ")).to_owned())
            .collect();
        return (Some(authors), parts[split..].join("-"));
    }
    while parts.len() > 1 && pytext::is_digit_str(parts[parts.len() - 1]) {
        parts.pop();
    }
    (None, parts.join("-"))
}

/// Capitalised words, small words kept low after the first, Roman numerals in capitals.
pub fn title_case(text: &str) -> String {
    let roman = regex(r"^[ivx]+('s)?$");
    let letters = regex(r"[ivx]+");
    let words: Vec<String> = text
        .split(' ')
        .enumerate()
        .map(|(i, w)| {
            if roman.is_match(w) && w.chars().count() <= 6 && !["i", "vi", "xi", "x"].contains(&w) {
                letters.replace_all(w, |c: &regex::Captures<'_>| c[0].to_uppercase()).into_owned()
            } else if i > 0 && SMALL_WORDS.contains(&w) {
                w.to_owned()
            } else {
                pytext::capitalize_first(w)
            }
        })
        .collect();
    words.join(" ")
}

/// A dash inside a title becomes a space unless a space already sits beside it.
fn dashes_to_spaces(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let before = i > 0 && chars[i - 1] == ' ';
            let after = chars.get(i + 1) == Some(&' ');
            if c == '-' && !before && !after {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// A park name from its download's file name.
pub fn archive_title(path: &str, park_file: Option<&str>) -> String {
    let (authors, title) = slug_parts(path, park_file);
    if authors.is_none() {
        return pytext::strip(&title.replace('_', " ")).to_owned();
    }
    let tag = regex(r"^(\[[^\]]*\d[^\]]*\]_*)+");
    let title = tag.replace(&title, "");
    let title = dashes_to_spaces(&title.replace("_-_", " - ").replace('_', " "));
    let title = collapse_space(&title);
    title_case(title.trim_matches(|c| c == ' ' || c == '-'))
}

/// A park name from a logo or icon image in its download, or `None`.
pub fn icon_title(names: &[String]) -> Option<String> {
    let marker = regex(r"(?i)logo|icon");
    let word = regex(r"(?i)\b(logo|icon)s?\b");
    let letters = regex(r"[A-Za-z]{3}");
    for name in names {
        let file = name.replace('\\', "/");
        let file = file.rsplit('/').next().unwrap_or("");
        let (stem, ext) = pytext::splitext(file);
        let stem = stem.replace('_', " ");
        if IMAGE_EXTENSIONS.contains(&ext.to_lowercase().as_str()) && marker.is_match(&stem) {
            let title = collapse_space(&word.replace_all(&stem, " "));
            let title = title.trim_matches(|c| c == ' ' || c == '-' || c == ',');
            if letters.is_match(title) {
                return Some(title.to_owned());
            }
        }
    }
    None
}

/// The name for a park whose saved name is a placeholder, and where it came from.
pub fn fallback_name(path: &str, park_file: Option<&str>, names: Option<&[String]>) -> Result<(String, &'static str)> {
    let found: Vec<String>;
    let names = match names {
        Some(n) => n,
        None => {
            found = if std::path::Path::new(path).exists() {
                Archive::open(path)?.files.into_iter().map(|f| f.name).collect()
            } else {
                Vec::new()
            };
            &found
        }
    };
    if let Some(icon) = icon_title(names) {
        return Ok((icon, "icon"));
    }
    Ok((archive_title(path, park_file), "archive name"))
}

/// The park's builders: from the catalogue when the download matches a park there, else from its file name.
pub fn download_authors(
    catalogue: &Catalogue,
    path: &str,
    park_file: Option<&str>,
    saved: Option<&str>,
) -> Result<Vec<String>> {
    if let Some(ne) = catalogue.match_download(path, saved)? {
        return Ok(ne.builders);
    }
    let (authors, _) = slug_parts(path, park_file);
    Ok(authors.unwrap_or_default().into_iter().filter(|a| a != "collabo").collect())
}

/// The name to show for a park saved as `saved`, and where it came from.
pub fn display_name(
    catalogue: &Catalogue,
    saved: &str,
    path: &str,
    park_file: Option<&str>,
    names: Option<&[String]>,
) -> Result<(String, &'static str)> {
    if let Some(ne) = catalogue.match_download(path, Some(saved))? {
        return Ok((ne.name, "NE catalog"));
    }
    if !is_placeholder(saved) {
        return Ok((clean_name(saved), "saved name"));
    }
    fallback_name(path, park_file, names)
}
