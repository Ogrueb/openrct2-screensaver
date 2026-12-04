//! The view editor's playlist properties: the keys it sets in a playlist, the generation options, the park order.

use std::collections::HashMap;
use std::path::Path;

use parkdata::pytext::is_space;
use parkdata::pyval::{py_eq, to_float, to_int};
use serde_json::{json, Value};
use viewgen::pyround::round_to;

use crate::defaults::{view_defaults, Table, PAN_CHANGES};
use crate::edits::park_key;
use crate::error::{Error, Result};
use crate::settings::parse_playlist;
use crate::text::{python_repr, truthy};

/// The plugin's property, the playlist table it lives in (`None`: the top level) and the playlist key.
const PROPS: [(&str, Option<&str>, &str); 7] = [
    ("inertia", Some("views"), "inertia"),
    ("panChanges", Some("views"), "pan_changes"),
    ("changeHold", Some("views"), "change_hold"),
    ("arriveHold", Some("views"), "arrive_hold"),
    ("returnHold", Some("views"), "return_hold"),
    ("titleMusic", None, "title_music"),
    ("titles", None, "titles"),
];

/// The Generation section's keys: the table (`None`: top level) and playlist key each sets.
const GENERATION: [(&str, Option<&str>, &str); 10] = [
    ("motion", Some("views"), "motion"),
    ("route", Some("views"), "route"),
    ("variants", Some("views"), "circuit_variants"),
    ("reverse", Some("views"), "circuit_reverse"),
    ("ridePans", Some("views"), "ride_pans"),
    ("parkMin", Some("views"), "park_min"),
    ("parkCap", Some("views"), "park_cap"),
    ("timeScale", Some("views"), "time_scale"),
    ("parkScripts", None, "park_scripts"),
    ("parkViews", None, "park_plugins"),
];

/// The title sequence's name: the playlist's `name`, else its file name.
pub fn playlist_name(playlist_path: &str, playlist: Option<&Table>) -> Result<String> {
    let read;
    let playlist = match playlist {
        Some(p) => p,
        None => {
            read = parse_playlist(&parkdata::pytext::read_file(playlist_path)?)?;
            &read
        }
    };
    name_of(playlist, playlist_path)
}

/// The name a playlist table gives, else the file's.
pub fn name_of(playlist: &Table, playlist_path: &str) -> Result<String> {
    match playlist.get("name").filter(|n| truthy(n)) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(Error::value("name must be a string")),
        None => {
            let base = parkdata::pytext::basename(playlist_path);
            Ok(parkdata::pytext::splitext(base).0.to_owned())
        }
    }
}

fn number_in(v: &Value, lo: f64, hi: f64) -> bool {
    v.is_number() && v.as_f64().is_some_and(|x| lo <= x && x <= hi)
}

fn acceptable(key: &str, v: &Value) -> bool {
    match key {
        "motion" => matches!(v.as_str(), Some("pans" | "static")),
        "route" => matches!(v.as_str(), Some("circuit" | "random" | "picks")),
        "variants" => (v.is_i64() || v.is_u64()) && number_in(v, 1.0, 10.0),
        "reverse" | "parkScripts" | "parkViews" => v.is_boolean(),
        "ridePans" => matches!(v.as_str(), Some("include" | "exclude" | "only")),
        "parkMin" => number_in(v, 0.0, 3600.0),
        "parkCap" => number_in(v, 10.0, 3600.0),
        "timeScale" => number_in(v, 0.25, 4.0),
        _ => false,
    }
}

/// The playlist's generation options as the editor's Generation section names them.
pub fn generation_values(defaults: &Table, playlist: &Table) -> Result<Value> {
    let get = |key: &str| defaults.get(key).ok_or_else(|| Error::value(format!("missing option {key}")));
    let ride_pans = match defaults.get("ride_pans") {
        Some(v) if truthy(v) => to_int(v)?,
        _ => 0,
    };
    let ride = if defaults.get("only").and_then(Value::as_str) == Some("rides") {
        "only"
    } else if ride_pans > 0 {
        "include"
    } else {
        "exclude"
    };
    let float = |key: &str| -> Result<Value> { Ok(parkdata::pyval::float_value(to_float(get(key)?)?)) };
    Ok(json!({
        "motion": get("motion")?,
        "route": get("route")?,
        "variants": to_int(get("circuit_variants")?)?,
        "reverse": truthy(get("circuit_reverse")?),
        "ridePans": ride,
        "parkMin": float("park_min")?,
        "parkCap": float("park_cap")?,
        "timeScale": float("time_scale")?,
        "parkScripts": playlist.get("park_scripts") != Some(&Value::Bool(false)),
        "parkViews": playlist.get("park_plugins") == Some(&Value::Bool(true)),
    }))
}

fn views_of(data: &mut Table) -> Result<&mut Table> {
    data.entry("views")
        .or_insert_with(|| Value::Object(Table::new()))
        .as_object_mut()
        .ok_or_else(|| Error::value("views is not a table"))
}

/// The editor's Generation values (plugin key to value) set in the playlist `data`.
pub fn apply_generation(data: &mut Table, generation: &Table) -> Result<()> {
    views_of(data)?;
    for (key, value) in generation {
        let Some((_, table, opt)) = GENERATION.iter().find(|(k, _, _)| k == key) else {
            continue;
        };
        if !acceptable(key, value) {
            return Err(Error::value(format!("generation {key}: {} is not acceptable", python_repr(value))));
        }
        if key == "ridePans" {
            let views = views_of(data)?;
            if value.as_str() == Some("exclude") {
                views.insert("ride_pans".into(), json!(0));
            } else {
                let current = match views.get("ride_pans") {
                    Some(v) => v.clone(),
                    None => view_defaults().get("ride_pans").cloned().unwrap_or(json!(0)),
                };
                if (if truthy(&current) { to_int(&current)? } else { 0 }) <= 0 {
                    views.insert("ride_pans".into(), json!(1));
                }
            }
            if value.as_str() == Some("only") {
                views.insert("only".into(), json!("rides"));
            } else if views.get("only").and_then(Value::as_str) == Some("rides") {
                views.shift_remove("only");
            }
        } else if (key == "parkScripts" && value == &Value::Bool(true)) || (key == "parkViews" && value == &Value::Bool(false)) {
            data.shift_remove(*opt);
        } else if table.is_some() {
            views_of(data)?.insert((*opt).to_owned(), value.clone());
        } else {
            data.insert((*opt).to_owned(), value.clone());
        }
    }
    Ok(())
}

/// The playlist with the editor's properties and park order applied: holds back to unscaled seconds (the
/// plugin's are times `time_scale`), Unset titles and title music removed, parks reordered by key (parks the
/// order does not name keep their place after it) and ticked on or off (`use`, park key to bool).
pub fn apply_props(playlist: &Table, props: &Table) -> Result<Table> {
    let mut data = playlist.clone();
    views_of(&mut data)?;
    let scale = {
        let views = views_of(&mut data)?;
        let raw = match views.get("time_scale") {
            Some(v) => to_float(v)?,
            None => to_float(view_defaults().get("time_scale").unwrap_or(&json!(1.0)))?,
        };
        if raw == 0.0 {
            1.0
        } else {
            raw
        }
    };
    for (key, table, opt) in PROPS {
        let Some(value) = props.get(key) else { continue };
        if matches!(key, "changeHold" | "arriveHold" | "returnHold") {
            let held = parkdata::pyval::float_value(round_to(to_float(value)? / scale, 2));
            put(&mut data, table, opt, held)?;
        } else if key == "panChanges" && !value.as_str().is_some_and(|s| PAN_CHANGES.contains(&s)) {
            return Err(Error::value(format!("panChanges must be one of: {}", PAN_CHANGES.join(", "))));
        } else if (key == "titles" && value.is_null()) || (key == "titleMusic" && value.as_str() == Some("keep")) {
            match table {
                Some(_) => {
                    views_of(&mut data)?.shift_remove(opt);
                }
                None => {
                    data.shift_remove(opt);
                }
            }
        } else {
            put(&mut data, table, opt, value.clone())?;
        }
    }
    if let Some(Value::Object(generation)) = props.get("generation") {
        apply_generation(&mut data, generation)?;
    }
    if views_of(&mut data)?.is_empty() {
        data.shift_remove("views");
    }
    if let (Some(Value::Array(order)), Some(Value::Array(parks))) = (props.get("order"), data.get("park")) {
        if !parks.is_empty() {
            let mut rank: HashMap<&str, usize> = HashMap::new();
            for (i, k) in order.iter().enumerate() {
                if let Some(k) = k.as_str() {
                    rank.insert(k, i);
                }
            }
            let mut keyed: Vec<(usize, usize, Value)> = Vec::new();
            for e in parks {
                let table = e.as_object().ok_or_else(|| Error::value("a park is a table"))?;
                let first = parks.iter().position(|other| other == e).unwrap_or(0);
                keyed.push((rank.get(park_key(table)?.as_str()).copied().unwrap_or(order.len()), first, e.clone()));
            }
            keyed.sort_by_key(|k| (k.0, k.1));
            data.insert("park".into(), Value::Array(keyed.into_iter().map(|k| k.2).collect()));
        }
    }
    if let Some(Value::Object(use_)) = props.get("use") {
        if let Some(Value::Array(parks)) = data.get_mut("park") {
            for e in parks {
                let table = e.as_object_mut().ok_or_else(|| Error::value("a park is a table"))?;
                match use_.get(&park_key(table)?) {
                    Some(Value::Bool(false)) => {
                        table.insert("use".into(), json!(false));
                    }
                    Some(Value::Bool(true)) => {
                        table.shift_remove("use");
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(data)
}

fn put(data: &mut Table, table: Option<&str>, opt: &str, value: Value) -> Result<()> {
    match table {
        Some(_) => views_of(data)?.insert(opt.to_owned(), value),
        None => data.insert(opt.to_owned(), value),
    };
    Ok(())
}

/// Python's `splitlines(keepends=True)`.
fn lines_kept(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let is_break = matches!(c, '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if !is_break {
            continue;
        }
        let mut end = i + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|&(_, n)| n == '\n') {
            chars.next();
            end += 1;
        }
        out.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn skip_space(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

/// `^\s*\[\[\s*park\s*\]\]`.
fn is_park_header(line: &str) -> bool {
    skip_space(line)
        .strip_prefix("[[")
        .map(skip_space)
        .and_then(|s| s.strip_prefix("park"))
        .map(skip_space)
        .is_some_and(|s| s.starts_with("]]"))
}

/// `^\s*\[{1,2}\s*park\s*\.`: a table below a park.
fn is_park_sub(line: &str) -> bool {
    let rest = skip_space(line);
    [2usize, 1].iter().any(|&n| {
        let brackets = "[".repeat(n);
        rest.strip_prefix(brackets.as_str())
            .map(skip_space)
            .and_then(|s| s.strip_prefix("park"))
            .map(skip_space)
            .is_some_and(|s| s.starts_with('.'))
    })
}

fn is_table_start(line: &str) -> bool {
    skip_space(line).starts_with('[')
}

fn first_park(text: &str) -> Option<Value> {
    let table = parkdata::profiles::parse_toml(text).ok()?;
    table.get("park")?.as_array()?.first().cloned()
}

/// The playlist's text with its `[[park]]` sections (each with its subtables, up to the next section) moved
/// into the order of `parks`, comments and layout kept; `None` when the text can't be split so.
pub fn reorder_parks(text: &str, parks: &[Value]) -> Option<String> {
    let lines = lines_kept(text);
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| is_park_header(lines[i])).collect();
    let first = *starts.first()?;
    let mut blocks: Vec<&[&str]> = Vec::new();
    let mut end = first;
    for (k, &start) in starts.iter().enumerate() {
        let stop = starts.get(k + 1).copied().unwrap_or(lines.len());
        let mut j = start + 1;
        while j < stop && !(is_table_start(lines[j]) && !is_park_sub(lines[j])) {
            j += 1;
        }
        if k + 1 < starts.len() && j < stop {
            return None;
        }
        blocks.push(&lines[start..j]);
        end = j;
    }
    let body: Vec<String> = blocks.iter().map(|b| format!("{}\n", b.concat().trim_end_matches('\n'))).collect();
    let mut current: Vec<Option<Value>> = body.iter().map(|b| first_park(b)).map(|p| p.map(Some)).collect::<Option<_>>()?;
    let mut order = Vec::new();
    for park in parks {
        let at = current.iter().position(|c| c.as_ref().is_some_and(|c| py_eq(c, park)))?;
        order.push(body[at].as_str());
        current[at] = None;
    }
    let rest = lines[end..].concat();
    let mut out = lines[..first].concat();
    out.push_str(&order.join("\n"));
    if !skip_space(&rest).is_empty() {
        out.push('\n');
        out.push_str(&rest);
    }
    let read = parkdata::profiles::parse_toml(&out).ok()?;
    let same = match read.get("park") {
        Some(Value::Array(found)) => found.len() == parks.len() && found.iter().zip(parks).all(|(a, b)| py_eq(a, b)),
        _ => false,
    };
    same.then_some(out)
}

/// A playlist file's table.
pub fn read_playlist(path: &Path) -> Result<Table> {
    parse_playlist(&parkdata::pytext::read_file(path)?)
}
