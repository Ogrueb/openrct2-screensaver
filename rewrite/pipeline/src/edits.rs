//! The view editor's edits, kept in `<playlist>.views.json`, and the live file's edits over them.

use std::fs;
use std::io::Write;
use std::path::Path;

use parkdata::{pyjson, pytext};
use serde_json::Value;

use crate::defaults::Table;
use crate::error::{Error, Result};
use crate::text::truthy;

/// Edits by park key: each park's `views`, whether its list was `arranged`, and the `screen` it was drawn in.
pub type Edits = Table;

/// A file-name friendly form of a park's name, at most `limit` long.
pub fn slug(text: &str, limit: usize) -> String {
    parkdata::profiles::slug(text, limit)
}

/// The stable id of a playlist park, used to match views set in the editor.
pub fn park_key(entry: &Table) -> Result<String> {
    let file = entry
        .get("file")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::value("a park entry needs a file"))?;
    let base = pytext::basename(file).to_owned();
    match entry.get("member") {
        Some(member) if truthy(member) => {
            let member = member.as_str().ok_or_else(|| Error::value("member must be a string"))?;
            Ok(format!("{base}|{member}"))
        }
        _ => Ok(base),
    }
}

/// Where a playlist's edits live.
pub fn edits_path(playlist_path: &str) -> String {
    format!("{}.views.json", pytext::splitext(playlist_path).0)
}

/// The edits of a views file; none when the file is missing.
pub fn load_edits(path: &Path) -> Result<Edits> {
    if !path.exists() {
        return Ok(Edits::new());
    }
    let text = fs::read_to_string(path)?;
    let data: Value = serde_json::from_str(&text)?;
    match data {
        Value::Object(mut m) => match m.shift_remove("parks") {
            None => Ok(Edits::new()),
            Some(Value::Object(parks)) => Ok(parks),
            Some(_) => Err(Error::value("parks is not a table")),
        },
        _ => Err(Error::value("a views file holds a table")),
    }
}

/// Whether an edit is kept: it has a view placed by hand, or its list was rearranged. Otherwise it is only
/// generated views carried over, which are generated afresh instead.
pub fn pinned(edit: &Value) -> Result<bool> {
    let table = edit.as_object().ok_or_else(|| Error::value("an edit is a table"))?;
    if table.get("arranged").is_some_and(truthy) {
        return Ok(true);
    }
    match table.get("views") {
        None => Ok(false),
        Some(Value::Array(views)) => {
            for view in views {
                let view = view.as_object().ok_or_else(|| Error::value("a view is a table"))?;
                if view.get("manual").is_some_and(truthy) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Some(_) => Err(Error::value("views is not a list")),
    }
}

/// The text of a views file.
pub fn edits_text(edits: &Edits) -> Result<String> {
    let mut parks: Vec<(&String, &Value)> = edits.iter().collect();
    parks.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::from("{\n \"version\": 1,\n \"parks\": {");
    for (i, (key, park)) in parks.iter().enumerate() {
        out.push_str(if i > 0 { ",\n" } else { "\n" });
        let table = park.as_object().ok_or_else(|| Error::value("an edit is a table"))?;
        let arranged = if table.get("arranged").is_some_and(truthy) { "\"arranged\": true, " } else { "" };
        out.push_str(&format!("  {}: {{{arranged}\"views\": [\n", pyjson::dumps(&Value::from(key.as_str()))));
        let views = table.get("views").and_then(Value::as_array).ok_or_else(|| Error::value("views is missing"))?;
        let lines: Vec<String> = views.iter().map(|v| format!("   {}", pyjson::dumps(v))).collect();
        out.push_str(&lines.join(",\n"));
        out.push_str("\n  ]}");
    }
    out.push_str("\n }\n}\n");
    Ok(out)
}

pub fn save_edits(path: &Path, edits: &Edits) -> Result<()> {
    let text = edits_text(edits)?;
    let mut file = fs::File::create(path)?;
    file.write_all(text.as_bytes())?;
    Ok(())
}

/// The views file's pinned edits with a live file's on top (resets and unpinned edits drop a park's).
pub fn apply_live_edits(edits: &Edits, live_edits: Option<&Table>, keys: &std::collections::HashSet<String>) -> Result<Edits> {
    let mut out = edits.clone();
    for (k, v) in live_edits.into_iter().flatten() {
        let Some(table) = v.as_object().filter(|_| keys.contains(k)) else {
            continue;
        };
        if table.get("reset").is_some_and(truthy) || !pinned(v)? {
            out.shift_remove(k);
        } else {
            let kept: Table =
                ["views", "arranged", "screen"].iter().filter_map(|key| table.get(*key).map(|x| ((*key).to_owned(), x.clone()))).collect();
            out.insert(k.clone(), Value::Object(kept));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keys_carry_the_member() {
        let entry: Table = serde_json::from_value(json!({"file": "a/b/park.zip", "member": "x.park"})).unwrap();
        assert_eq!(park_key(&entry).unwrap(), "park.zip|x.park");
        let plain: Table = serde_json::from_value(json!({"file": "park.park"})).unwrap();
        assert_eq!(park_key(&plain).unwrap(), "park.park");
    }

    #[test]
    fn a_hand_placed_view_pins_an_edit() {
        assert!(pinned(&json!({"views": [{"manual": true}]})).unwrap());
        assert!(pinned(&json!({"arranged": true, "views": []})).unwrap());
        assert!(!pinned(&json!({"views": [{"x": 1}]})).unwrap());
    }

    #[test]
    fn views_files_are_written_one_view_a_line() {
        let edits: Edits = serde_json::from_value(json!({"b.park": {"views": [{"x": 1}]}, "a.park": {"arranged": true, "views": [{"x": 2}, {"x": 3}]}})).unwrap();
        let text = edits_text(&edits).unwrap();
        assert!(text.starts_with("{\n \"version\": 1,\n \"parks\": {\n  \"a.park\": {\"arranged\": true, \"views\": [\n   {\"x\": 2},\n   {\"x\": 3}\n  ]},\n"));
        assert!(text.ends_with("\n }\n}\n"));
    }
}
