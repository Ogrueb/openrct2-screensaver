//! Per-park profiles: what a park needs beyond the general view heuristics, kept once per park in
//! `parks/<slug>.toml` and merged into every playlist that plays it.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::error::{Error, Result};
use crate::pyval::{get, get_table, items, py_eq, remove, to_float, to_int, truthy};
use crate::{pytext, root, userdata};

/// A profile (or any other table of the files): its tables are free-form JSON.
pub type Table = Map<String, Value>;

const EXTRAS: [&str; 10] = [
    "animations",
    "animation_hold",
    "animation_views",
    "animation_cues",
    "cue_hold",
    "cue_wait",
    "cue_move",
    "show",
    "show_hold",
    "show_at",
];
const PROFILE_ORDER: [&str; 8] = ["companions", "match", "views", "extras", "companion", "spot", "animation", "show"];

/// The shipped profiles' folder, as the tools spell it (`<root>/tools/../parks`).
pub fn profile_dir() -> PathBuf {
    root::project_root().map_or_else(|| PathBuf::from("parks"), |r| PathBuf::from(format!("{}/tools/../parks", r.display())))
}

/// Tile list of inclusive boxes `[x0, y0, x1, y1]`.
pub fn tiles(boxes: &Value) -> Result<Vec<(i64, i64)>> {
    let mut out = Vec::new();
    for b in items(boxes)? {
        let corner = items(b)?;
        let [x0, y0, x1, y1] = corner else {
            return Err(Error::value("a box needs four numbers"));
        };
        let (x0, y0, x1, y1) = (to_int_strict(x0)?, to_int_strict(y0)?, to_int_strict(x1)?, to_int_strict(y1)?);
        for x in x0.min(x1)..=x0.max(x1) {
            for y in y0.min(y1)..=y0.max(y1) {
                out.push((x, y));
            }
        }
    }
    Ok(out)
}

fn to_int_strict(v: &Value) -> Result<i64> {
    match v {
        Value::Number(n) if n.is_i64() => Ok(n.as_i64().unwrap_or(0)),
        Value::Bool(b) => Ok(i64::from(*b)),
        _ => Err(Error::value("a box needs integers")),
    }
}

fn tile_value((x, y): (i64, i64)) -> Value {
    json!([x, y])
}

fn tiles_value(boxes: &Value) -> Result<Value> {
    Ok(Value::Array(tiles(boxes)?.into_iter().map(tile_value).collect()))
}

fn toml_to_json(v: toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::from(i),
        toml::Value::Float(f) => crate::pyval::float_value(f),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(a) => Value::Array(a.into_iter().map(toml_to_json).collect()),
        toml::Value::Table(t) => Value::Object(t.into_iter().map(|(k, v)| (k, toml_to_json(v))).collect()),
    }
}

/// A TOML document as a table.
pub fn parse_toml(text: &str) -> Result<Table> {
    match toml_to_json(toml::Value::Table(text.parse::<toml::Table>()?)) {
        Value::Object(t) => Ok(t),
        _ => Err(Error::value("not a table")),
    }
}

/// Every profile of the repository folder and, with `user`, the ones in the user folder on top.
pub fn load(directory: &Path, user: bool) -> Result<Table> {
    let mut profiles = Table::new();
    let user_dir = user.then(userdata::parks);
    for (folder, source) in [(Some(directory.to_path_buf()), "repo"), (user_dir, "user")] {
        let Some(folder) = folder.filter(|f| f.is_dir()) else {
            continue;
        };
        for (stem, profile) in read_folder(&folder)? {
            let mut profile = profile;
            profile.as_object_mut().map(|p| p.insert("source".into(), Value::from(source)));
            profiles.insert(stem, profile);
        }
    }
    Ok(profiles)
}

fn known_keys(table: &Value, allowed: &[&str]) -> Result<Vec<String>> {
    match table {
        Value::Object(m) => Ok(m.keys().filter(|k| !allowed.contains(&k.as_str())).cloned().collect()),
        other if !truthy(other) => Ok(Vec::new()),
        _ => Err(Error::value("not a table")),
    }
}

fn sorted(mut v: Vec<String>) -> String {
    v.sort();
    v.join(", ")
}

/// The profiles of `*.toml` in a folder, each with its stem as `id` and its file as `path`.
pub fn read_folder(directory: &Path) -> Result<Table> {
    let mut names: Vec<String> =
        fs::read_dir(directory)?.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<_>>()?;
    names.sort();
    let mut profiles = Table::new();
    for file_name in names.iter().filter(|n| n.ends_with(".toml")) {
        let stem = &file_name[..file_name.len() - 5];
        let bytes = fs::read(directory.join(file_name))?;
        let text = String::from_utf8(bytes).map_err(|e| Error::Toml(e.to_string()))?;
        let mut profile = parse_toml(&text)?;
        let as_value = Value::Object(profile.clone());
        let matched = get_table(&as_value, "match")?;
        if !matched.and_then(|m| m.get("name")).is_some_and(truthy) {
            return Err(Error::value(format!("parks/{file_name}: [match] needs a name")));
        }
        if !matches!(profile.get("name"), None | Some(Value::String(_))) {
            return Err(Error::value(format!("parks/{file_name}: name must be a string (the park's shown name)")));
        }
        if profile.get("companions").is_some_and(|c| c != &Value::Bool(false)) {
            return Err(Error::value(format!("parks/{file_name}: companions can only be false (no companion of the park runs)")));
        }
        let unknown = known_keys(profile.get("extras").unwrap_or(&Value::Null), &EXTRAS)?;
        if !unknown.is_empty() {
            return Err(Error::value(format!(
                "parks/{file_name}: unknown [extras] key(s) {} (known: {})",
                sorted(unknown),
                EXTRAS.join(", ")
            )));
        }
        for (companion, settings) in table_of(profile.get("companion"))? {
            let unknown = known_keys(settings, &["pause_during_pans", "pause_above_zoom", "zoom_rates", "patch"])?;
            if !unknown.is_empty() {
                return Err(Error::value(format!("parks/{file_name}: unknown [companion.{companion}] key(s) {}", sorted(unknown))));
            }
            for patch in items(get(settings, "patch")?)? {
                let ok = get(patch, "id")?.is_string()
                    && get(patch, "set")?.is_object()
                    && patch.as_object().is_some_and(|p| p.keys().all(|k| k == "id" || k == "set"));
                if !ok {
                    return Err(Error::value(format!(
                        "parks/{file_name}: a [[companion.{companion}.patch]] needs an id and a set table only"
                    )));
                }
            }
        }
        for (name, change) in table_of(profile.get("animation"))? {
            let unknown = match change {
                Value::Object(_) => known_keys(change, &["off", "hold", "z", "zoom", "rotation", "cue"])?,
                _ => vec!["(not a table)".to_owned()],
            };
            if !unknown.is_empty() {
                return Err(Error::value(format!(
                    "parks/{file_name}: unknown [animation.\"{name}\"] key(s) {} (known: off, hold, z, zoom, rotation, cue)",
                    sorted(unknown)
                )));
            }
        }
        profile.insert("id".into(), Value::from(stem));
        profile.insert("path".into(), Value::from(pytext::path_text(&directory.join(file_name))));
        profiles.insert(stem.to_owned(), Value::Object(profile));
    }
    Ok(profiles)
}

/// The entries of a table-valued key (`{}` when missing).
fn table_of(v: Option<&Value>) -> Result<Vec<(&String, &Value)>> {
    match v {
        None => Ok(Vec::new()),
        Some(Value::Object(m)) => Ok(m.iter().collect()),
        Some(_) => Err(Error::value("not a table")),
    }
}

fn required<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.as_object().and_then(|m| m.get(key)).ok_or_else(|| Error::value(format!("missing key {key}")))
}

/// Spots and shows of all profiles, as `companions` uses them.
#[derive(Debug, Default, Clone)]
pub struct Definitions {
    /// Spots by (companion, park name), in order of appearance.
    pub spots: HashMap<(String, String), Vec<Table>>,
    /// The shows by name.
    pub shows: Table,
}

pub fn definitions(profiles: &Table) -> Result<Definitions> {
    let mut defs = Definitions::default();
    for profile in profiles.values() {
        let park = required(required(profile, "match")?, "name")?;
        let park_name = park.as_str().ok_or_else(|| Error::value("park name"))?.to_owned();
        for spot in items(get(profile, "spot")?)? {
            let mut s = Table::new();
            s.insert("name".into(), required(spot, "name")?.clone());
            s.insert("tiles".into(), tiles_value(required(spot, "boxes")?)?);
            if let Some(z) = spot.get("z") {
                s.insert("z".into(), Value::from(to_int(z)?));
            }
            if let Some(cue) = spot.get("cue") {
                match cue {
                    Value::Object(_) => s.insert("cue".into(), cue.clone()),
                    _ => return Err(Error::value("cue is not a table")),
                };
            }
            for key in ["zoom", "rotation", "hold"] {
                if let Some(v) = spot.get(key) {
                    s.insert(key.into(), v.clone());
                }
            }
            let companion = required(spot, "companion")?.as_str().ok_or_else(|| Error::value("companion"))?.to_owned();
            defs.spots.entry((companion, park_name.clone())).or_default().push(s);
        }
        let id = get(profile, "id")?.as_str().unwrap_or("").to_owned();
        for (name, show) in table_of(profile.get("show"))? {
            if defs.shows.contains_key(name) {
                return Err(Error::value(format!("parks/{id}.toml: show '{name}' is defined twice")));
            }
            defs.shows.insert(name.clone(), show_definition(&id, name, show, park)?);
        }
    }
    Ok(defs)
}

fn show_definition(id: &str, name: &str, show: &Value, park: &Value) -> Result<Value> {
    let steps = required(show, "steps")?;
    let step_count = steps.as_array().map_or(0, Vec::len) as i64;
    let mut d = Table::new();
    d.insert("companion".into(), required(show, "companion")?.clone());
    d.insert("park".into(), park.clone());
    d.insert("steps".into(), steps.clone());
    d.insert("hold".into(), crate::pyval::float_value(to_float(required(show, "hold")?)?));
    if let Some(view) = show.get("view") {
        d.insert("view".into(), view.clone());
        if let Some(path) = show.get("path") {
            let mut x = required(view, "x")?.clone();
            let mut y = required(view, "y")?.clone();
            let mut out = Vec::new();
            for p in items(path)? {
                x = p.get("x").unwrap_or(&x).clone();
                y = p.get("y").unwrap_or(&y).clone();
                let mut point = Table::new();
                point.insert("x".into(), x.clone());
                point.insert("y".into(), y.clone());
                point.insert("ticks".into(), Value::from(to_int(required(p, "ticks")?)?));
                if let Some(z) = p.get("z") {
                    point.insert("z".into(), Value::from(to_int(z)?));
                }
                out.push(Value::Object(point));
            }
            d.insert("path".into(), Value::Array(out));
            if let Some(step) = show.get("path_step") {
                let step = to_int(step)?;
                if !(-step_count..step_count).contains(&step) {
                    return Err(Error::value(format!(
                        "parks/{id}.toml: show '{name}' path_step {step} is not one of its {step_count} steps"
                    )));
                }
                d.insert("pathStep".into(), Value::from(step.rem_euclid(step_count)));
            }
        }
    } else if let Some(spot) = show.get("spot") {
        let mut s = Table::new();
        s.insert("tiles".into(), tiles_value(required(spot, "boxes")?)?);
        for key in ["zoom", "rotation"] {
            if let Some(v) = spot.get(key) {
                s.insert(key.into(), Value::from(to_int(v)?));
            }
        }
        d.insert("spot".into(), Value::Object(s));
    } else {
        return Err(Error::value(format!("parks/{id}.toml: show '{name}' needs a view or a spot")));
    }
    Ok(Value::Object(d))
}

/// The profile for a playlist park: the one the entry names, else the best match, else `None`.
pub fn find<'a>(
    profiles: &'a Table,
    entry: &Value,
    saved_name: &str,
    map_size: &[Value],
    file_name: &str,
) -> Result<Option<&'a Value>> {
    match get(entry, "profile")? {
        Value::Bool(false) => return Ok(None),
        Value::String(chosen) => {
            return profiles.get(chosen).map(Some).ok_or_else(|| {
                let mut names: Vec<String> = profiles.keys().cloned().collect();
                names.sort();
                Error::value(format!("{saved_name}: unknown profile '{chosen}' (in parks/: {})", names.join(", ")))
            })
        }
        Value::Null | Value::Bool(true) => {}
        _ => return Err(Error::value(format!("{saved_name}: profile must be a name or false"))),
    }
    let mut matches: Vec<(i64, &str, &Value)> = Vec::new();
    for profile in profiles.values() {
        let m = required(profile, "match")?;
        if required(m, "name")?.as_str() != Some(saved_name) {
            continue;
        }
        if let Some(size) = m.get("map") {
            let theirs = size.as_array().ok_or_else(|| Error::value("map is not a list"))?;
            if theirs.len() != map_size.len() || !theirs.iter().zip(map_size).all(|(a, b)| py_eq(a, b)) {
                continue;
            }
        }
        if m.get("file").is_some_and(|f| f.as_str() != Some(file_name)) {
            continue;
        }
        let ties = i64::from(m.get("map").is_some()) + i64::from(m.get("file").is_some());
        matches.push((ties, get(profile, "id")?.as_str().unwrap_or(""), profile));
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    if matches.len() > 1 && matches[0].0 == matches[1].0 {
        return Err(Error::value(format!(
            "{saved_name}: profiles {} and {} both match; add map or file to [match]",
            matches[0].1, matches[1].1
        )));
    }
    Ok(matches.first().map(|m| m.2))
}

/// Per companion: `{"patches": [...], "pause": bool, ...}` for the companion host's park list.
pub fn companion_settings(profile: Option<&Value>) -> Result<Value> {
    let mut out = Table::new();
    let Some(profile) = profile else {
        return Ok(Value::Object(out));
    };
    for (companion, settings) in table_of(profile.as_object().and_then(|p| p.get("companion")))? {
        let mut s = Table::new();
        let patches = items(get(settings, "patch")?)?;
        if !patches.is_empty() {
            let mut list = Vec::new();
            for p in patches {
                let set = required(p, "set")?;
                if !set.is_object() {
                    return Err(Error::value("set is not a table"));
                }
                list.push(json!({"id": required(p, "id")?.clone(), "set": set.clone()}));
            }
            s.insert("patches".into(), Value::Array(list));
        }
        if truthy(get(settings, "pause_during_pans")?) {
            s.insert("pause".into(), Value::Bool(true));
        }
        if let Some(z) = settings.get("pause_above_zoom") {
            s.insert("pauseAboveZoom".into(), Value::from(to_int(z)?));
        }
        let rates = get(settings, "zoom_rates")?;
        if truthy(rates) {
            let mut zr = Table::new();
            for (k, v) in rates.as_object().ok_or_else(|| Error::value("zoom_rates is not a table"))? {
                zr.insert(to_int(&Value::from(k.as_str()))?.to_string(), crate::pyval::float_value(to_float(v)?));
            }
            s.insert("zoomRates".into(), Value::Object(zr));
        }
        out.insert(companion.clone(), Value::Object(s));
    }
    Ok(Value::Object(out))
}

/// The playlist entry with the profile merged under it.
pub fn apply(profile: Option<&Value>, entry: &Table, park_plugins: bool) -> Result<Table> {
    let Some(profile) = profile else {
        return Ok(entry.clone());
    };
    let mut merged = entry.clone();
    if park_plugins {
        for (k, v) in get_table(profile, "extras")?.into_iter().flatten() {
            merged.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let animation = get(profile, "animation")?;
        if truthy(animation) {
            merged.insert("animation_overrides".into(), animation.clone());
        }
    }
    let mut views = get_table(profile, "views")?.cloned().unwrap_or_default();
    if let Some(own) = entry.get("views") {
        let own = if truthy(own) { own.as_object().ok_or_else(|| Error::value("views is not a table"))? } else { &Table::new() };
        views.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    merged.insert("views".into(), Value::Object(views));
    let name = get(profile, "name")?;
    if truthy(name) {
        merged.entry("name").or_insert_with(|| name.clone());
    }
    if get(profile, "companions")? == &Value::Bool(false) {
        merged.entry("companions").or_insert_with(|| json!([]));
    }
    Ok(merged)
}

fn copy_tables(data: &Table) -> Table {
    data.iter().filter(|(k, _)| !matches!(k.as_str(), "id" | "path" | "source")).map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn section_table<'a>(data: &'a mut Table, section: &str) -> Result<&'a mut Table> {
    data.entry(section).or_insert_with(|| Value::Object(Table::new())).as_object_mut().ok_or_else(|| Error::value("not a table"))
}

/// The profile data with the changes applied, in a new table; `null` deletes a key.
pub fn change_data(data: &Table, changes: &Value) -> Result<Table> {
    let mut data = copy_tables(data);
    if let Some(c) = changes.get("companions") {
        if c == &Value::Bool(false) {
            data.insert("companions".into(), Value::Bool(false));
        } else {
            remove(&mut data, "companions");
        }
    }
    for section in ["views", "extras"] {
        let Some(wanted) = get_table(changes, section)? else {
            continue;
        };
        for (k, v) in wanted {
            let table = section_table(&mut data, section)?;
            if v.is_null() {
                remove(table, k);
            } else {
                table.insert(k.clone(), v.clone());
            }
            if table.is_empty() {
                remove(&mut data, section);
            }
        }
    }
    if let Some(all) = get_table(changes, "animation")? {
        for (name, change) in all {
            let mut table: Table = get_table(&Value::Object(data.clone()), "animation")?.cloned().unwrap_or_default();
            let mut entry: Table = table.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
            let wanted = match change {
                Value::Null => Table::new(),
                Value::Object(m) => m.clone(),
                _ => return Err(Error::value("an animation change is a table")),
            };
            for (k, v) in &wanted {
                if !v.is_null() {
                    entry.insert(k.clone(), v.clone());
                }
            }
            for (k, v) in &wanted {
                if v.is_null() {
                    remove(&mut entry, k);
                }
            }
            if !entry.is_empty() && !change.is_null() {
                table.insert(name.clone(), Value::Object(entry));
            } else {
                remove(&mut table, name);
            }
            if table.is_empty() {
                remove(&mut data, "animation");
            } else {
                data.insert("animation".into(), Value::Object(table));
            }
        }
    }
    if let Some(all) = get_table(changes, "show")? {
        for (name, change) in all {
            let mut shows: Table = get_table(&Value::Object(data.clone()), "show")?.cloned().unwrap_or_default();
            let Some(show) = shows.get_mut(name).and_then(Value::as_object_mut) else {
                return Err(Error::value(format!("show '{name}' is not defined in the park's profile")));
            };
            for (k, v) in change.as_object().ok_or_else(|| Error::value("a show change is a table"))? {
                if v.is_null() {
                    remove(show, k);
                } else {
                    show.insert(k.clone(), v.clone());
                }
            }
            data.insert("show".into(), Value::Object(shows));
        }
    }
    let mut keys: Vec<String> = data.keys().cloned().collect();
    keys.sort_by_key(|k| PROFILE_ORDER.iter().position(|o| o == k).unwrap_or(PROFILE_ORDER.len()));
    Ok(keys.into_iter().filter_map(|k| data.get(&k).map(|v| (k.clone(), v.clone()))).collect())
}

/// A file-name friendly form of a text: runs of other characters become `-`, at most `limit` long.
pub fn slug(text: &str, limit: usize) -> String {
    let lower = text.to_lowercase();
    let mut s = String::new();
    let mut in_run = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            s.push(c);
            in_run = false;
        } else if !in_run {
            s.push('-');
            in_run = true;
        }
    }
    let cut: String = s.trim_matches('-').chars().take(limit).collect();
    let cut = cut.trim_end_matches('-');
    if cut.is_empty() {
        "park".to_owned()
    } else {
        cut.to_owned()
    }
}

/// A file name for a new profile of a park, not one of `taken`.
pub fn new_stem(saved_name: &str, taken: &std::collections::HashSet<String>) -> String {
    let mut stem = slug(saved_name, 40);
    let mut n = 2;
    while taken.contains(&stem) {
        stem = format!("{}-{n}", slug(saved_name, 40));
        n += 1;
    }
    stem
}

/// What `change` needs of the park: its profile (a stem, or none), saved name and map size.
#[derive(Debug, Clone)]
pub struct ParkRef {
    pub profile: Option<String>,
    pub saved_name: String,
    pub map_size: Vec<Value>,
}

fn plain(p: &Value) -> Table {
    p.as_object().map(copy_tables).unwrap_or_default()
}

/// Applies changes to a park's profile in the user folder, creating one when it has none. `write` writes
/// the file (the settings page keeps backups). A copy that no longer differs from what ships is removed,
/// and a change that leaves the profiles unreadable is undone. Returns the profile's stem.
pub fn change(
    park: &ParkRef,
    changes: &Value,
    write: &mut dyn FnMut(&Path, &Table) -> Result<()>,
    user_parks: Option<&Path>,
) -> Result<String> {
    let user_parks = user_parks.map_or_else(userdata::parks, Path::to_path_buf);
    let repo = profile_dir();
    let (stem, path, before, data);
    match park.profile.as_deref().filter(|s| !s.is_empty()) {
        Some(chosen) => {
            let valid = chosen.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && chosen.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !valid {
                return Err(Error::value(format!("bad profile name '{chosen}'")));
            }
            stem = chosen.to_owned();
            path = user_parks.join(format!("{stem}.toml"));
            if path.exists() {
                let bytes = fs::read(&path)?;
                data = parse_toml(&String::from_utf8(bytes.clone()).map_err(|e| Error::Toml(e.to_string()))?)?;
                before = Some(bytes);
            } else {
                let known = load(&repo, true)?;
                let from = known.get(&stem).ok_or_else(|| Error::value(format!("no profile '{stem}'")))?;
                fs::create_dir_all(&user_parks)?;
                fs::copy(from.get("path").and_then(Value::as_str).unwrap_or(""), &path)?;
                data = parse_toml(&String::from_utf8(fs::read(&path)?).map_err(|e| Error::Toml(e.to_string()))?)?;
                before = None;
            }
        }
        None => {
            let taken = load(&repo, true)?.keys().cloned().collect();
            stem = new_stem(&park.saved_name, &taken);
            path = user_parks.join(format!("{stem}.toml"));
            before = None;
            let mut m = Table::new();
            m.insert("name".into(), Value::from(park.saved_name.as_str()));
            m.insert("map".into(), Value::Array(park.map_size.clone()));
            let mut d = Table::new();
            d.insert("match".into(), Value::Object(m));
            data = d;
        }
    }
    let data = change_data(&data, changes)?;
    fs::create_dir_all(&user_parks)?;
    write(&path, &data)?;
    if let Err(e @ (Error::Value(_) | Error::Toml(_))) = load(&repo, true) {
        match &before {
            None => fs::remove_file(&path)?,
            Some(bytes) => fs::write(&path, bytes)?,
        }
        return Err(e);
    }
    let shipped = load(&repo, false)?.get(&stem).map(plain);
    let only_match = data.len() == 1 && data.contains_key("match");
    if shipped.as_ref().is_some_and(|s| s == &data) || (shipped.is_none() && only_match) {
        fs::remove_file(&path)?;
    }
    Ok(stem)
}
