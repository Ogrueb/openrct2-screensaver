//! config.ini edits for a sandbox: the cell's settings set over a copy of the user's file.

use indexmap::IndexMap;
use parkdata::pytext;
use pipeline::text::{percent_g, python_str};
use serde_json::{Map, Value};

/// The text of a value as `config.ini` holds it.
pub fn ini_value(value: &Value) -> String {
    match value {
        Value::Bool(b) => b.to_string(),
        Value::Number(n) if n.is_f64() => percent_g(n.as_f64().unwrap_or(f64::NAN)),
        Value::Number(n) => n.to_string(),
        other => {
            let text = python_str(other);
            // an enum such as SOFTWARE_HWD or OPENGL is written bare
            if !text.is_empty() && text.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') {
                text
            } else {
                format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
            }
        }
    }
}

/// `str.splitlines()`.
fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => lines.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// config.ini with `{section: {key: value}}` set, keeping everything else as it was.
pub fn patch_ini(text: &str, overrides: &IndexMap<String, Map<String, Value>>) -> String {
    let mut lines = split_lines(text);
    for (section, values) in overrides {
        let header = format!("[{section}]");
        let wanted = header.to_lowercase();
        let start = match lines.iter().position(|l| pytext::strip(l).to_lowercase() == wanted) {
            Some(i) => i,
            None => {
                lines.push(String::new());
                lines.push(header);
                lines.len() - 1
            }
        };
        let mut end = (start + 1..lines.len()).find(|&i| pytext::strip(&lines[i]).starts_with('[')).unwrap_or(lines.len());
        for (key, value) in values {
            let line = format!("{key} = {}", ini_value(value));
            let found = (start + 1..end).find(|&i| pytext::strip(lines[i].split('=').next().unwrap_or("")) == key);
            match found {
                Some(i) => lines[i] = line,
                None => {
                    lines.insert(end, line);
                    end += 1;
                }
            }
        }
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_are_written_as_the_game_reads_them() {
        assert_eq!(ini_value(&json!(true)), "true");
        assert_eq!(ini_value(&json!(1.0)), "1");
        assert_eq!(ini_value(&json!("OPENGL")), "OPENGL");
        assert_eq!(ini_value(&json!("a\"b")), "\"a\\\"b\"");
    }

    #[test]
    fn sections_are_patched_in_place() {
        let mut over = IndexMap::new();
        over.insert("general".to_owned(), serde_json::from_str::<Map<String, Value>>(r#"{"a": 1, "b": 2}"#).unwrap());
        assert_eq!(patch_ini("[general]\na = 0\n[x]\nc = 1\n", &over), "[general]\na = 1\nb = 2\n[x]\nc = 1\n");
    }
}
