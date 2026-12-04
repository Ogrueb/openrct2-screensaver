//! The view editor's park settings: the values in force, the changes the editor makes to a park's profile, and
//! the zoom a window moves views by.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use parkdata::companions::{self, Companion, SpotQuery, Track};
use parkdata::profiles::{self, Definitions, ParkRef};
use parkdata::pyval::{py_eq, to_float, to_int};
use routes::View;
use serde_json::{json, Map, Value};

use crate::defaults::{merged_defaults, Table, ANIMATION_VIEWS, CUE_HOLD};
use crate::error::{Error, Result};
use crate::text::truthy;

/// The plugin's park settings and the profile's `[views]` key each one reads.
const PARK_SETTINGS: [(&str, &str); 12] = [
    ("towers", "tower_views"),
    ("rides", "ride_pans"),
    ("count", "count"),
    ("zoomMin", "zoom_min"),
    ("zoomMax", "zoom_max"),
    ("pan", "pan"),
    ("panTolerance", "pan_tolerance"),
    ("parkCap", "park_cap"),
    ("returnPan", "return_pan"),
    ("companionPans", "companion_pans"),
    ("events", "events"),
    ("showPan", "show_pan"),
];

/// The event settings and the profile's `[extras]` key each one reads.
const PARK_EXTRAS: [(&str, &str); 2] = [("animationHold", "animation_hold"), ("show", "show")];

/// Levels a window may come out tighter than its views' frame before they step out.
const ZOOM_SLACK: f64 = 0.25;

/// How many zoom levels views framed for the `design` window move out in a `window` of another size.
pub fn zoom_offset(design: Option<[f64; 2]>, window: Option<[f64; 2]>) -> i64 {
    let (Some(design), Some(window)) = (design, window) else {
        return 0;
    };
    if design.iter().chain(window.iter()).any(|&n| n <= 0.0) {
        return 0;
    }
    let scale = (window[0] / design[0]).min(window[1] / design[1]);
    ((1.0 / scale).log2() - ZOOM_SLACK).ceil() as i64
}

/// Views at the window's zoom levels, kept within the game's -2..3.
pub fn scale_views(views: &[View], offset: i64) -> Vec<View> {
    if offset == 0 {
        return views.to_vec();
    }
    views
        .iter()
        .map(|v| {
            let mut v = v.clone();
            v.zoom = v.zoom.map(|z| (z + offset).clamp(-2, 3));
            v
        })
        .collect()
}

fn lookup<'a>(table: &'a Table, key: &str) -> Result<&'a Value> {
    table.get(key).ok_or_else(|| Error::value(format!("missing option {key}")))
}

fn whole(v: &Value) -> Result<i64> {
    Ok(to_int(v)?)
}

fn float(v: &Value) -> Result<f64> {
    Ok(to_float(v)?)
}

fn float_value(f: f64) -> Value {
    parkdata::pyval::float_value(f)
}

fn in_table<'a>(v: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    v.and_then(Value::as_object).and_then(|m| m.get(key))
}

/// Whether the profile (when there is one, and not an empty table) has a value under `key`.
fn profile_part<'a>(profile: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    in_table(profile, key)
}

/// A park's settings as the view editor shows them: the values in force, the park's profile and how to match
/// a new one, the keys its profile sets (`adjusted`) and the keys the playlist's entry sets (`locked`).
/// `scripts` and `events` are `None` for a park that has none.
#[allow(clippy::too_many_arguments)]
pub fn park_settings(
    opts: &Table,
    profile: Option<&Value>,
    own_views: &HashSet<String>,
    saved_name: &str,
    map_wh: (i64, i64),
    scripts: Option<bool>,
    events: Option<bool>,
    event_facts: Option<&Value>,
) -> Result<Value> {
    let profile = profile.filter(|p| truthy(p));
    let profile_views = profile_part(profile, "views").and_then(Value::as_object);
    let mut adjusted: Vec<Value> =
        PARK_SETTINGS.iter().filter(|(_, opt)| profile_views.is_some_and(|v| v.contains_key(*opt))).map(|(k, _)| json!(k)).collect();
    if profile_part(profile, "companions") == Some(&Value::Bool(false)) {
        adjusted.push(json!("scripts"));
    }
    let or_zero = |key: &str| -> Result<i64> {
        let v = lookup(opts, key)?;
        if truthy(v) {
            whole(v)
        } else {
            Ok(0)
        }
    };
    let pan = lookup(opts, "pan")?;
    let mut locked: Vec<Value> = PARK_SETTINGS.iter().filter(|(_, opt)| own_views.contains(*opt)).map(|(k, _)| json!(k)).collect();
    let mut out = Map::new();
    out.insert("profile".into(), profile.and_then(|p| p.get("id")).cloned().unwrap_or(Value::Null));
    out.insert("savedName".into(), json!(saved_name));
    out.insert("mapSize".into(), json!([map_wh.0, map_wh.1]));
    out.insert("towers".into(), json!(or_zero("tower_views")? > 0));
    out.insert("rides".into(), json!(or_zero("ride_pans")? > 0));
    out.insert("count".into(), json!(whole(lookup(opts, "count")?)?));
    out.insert("zoomMin".into(), json!(whole(lookup(opts, "zoom_min")?)?));
    out.insert("zoomMax".into(), json!(whole(lookup(opts, "zoom_max")?)?));
    out.insert("pan".into(), if pan.as_str() == Some("auto") { pan.clone() } else { float_value(float(pan)?) });
    out.insert("panTolerance".into(), float_value(float(lookup(opts, "pan_tolerance")?)?));
    out.insert("parkCap".into(), float_value(float(lookup(opts, "park_cap")?)?));
    out.insert("returnPan".into(), json!(truthy(lookup(opts, "return_pan")?)));
    out.insert("companionPans".into(), lookup(opts, "companion_pans")?.clone());
    if let Some(scripts) = scripts {
        out.insert("scripts".into(), json!(scripts));
    }
    if let Some(events) = events {
        out.insert("events".into(), json!(events));
    }
    out.insert("showPan".into(), float_value(float(lookup(opts, "show_pan")?)?));
    // adjusted and locked come before the optional members in the Python's dict; the order is not compared
    if let Some(facts) = event_facts.filter(|f| truthy(f)) {
        out.insert("eventFacts".into(), facts.clone());
        out.insert("animationHold".into(), facts.get("animationHold").cloned().unwrap_or(Value::Null));
        out.insert("show".into(), facts.get("show").cloned().unwrap_or(Value::Null));
        let spots = facts.get("spots").and_then(Value::as_array).ok_or_else(|| Error::value("event facts need spots"))?;
        let mut by_name = Map::new();
        for a in spots {
            let mut one = Map::new();
            one.insert("off".into(), json!(!a.get("on").is_some_and(truthy)));
            if let Some(hold) = a.get("hold") {
                one.insert("hold".into(), hold.clone());
            }
            by_name.insert(a.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(), Value::Object(one));
        }
        out.insert("spots".into(), Value::Object(by_name));
        let shows = facts.get("shows").and_then(Value::as_array).ok_or_else(|| Error::value("event facts need shows"))?;
        let mut defs = Map::new();
        for sh in shows.iter().filter(|s| s.get("own").is_some_and(truthy)) {
            let one: Map<String, Value> =
                ["hold", "view", "path"].iter().filter_map(|k| sh.get(*k).map(|v| ((*k).to_owned(), v.clone()))).collect();
            defs.insert(sh.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(), Value::Object(one));
        }
        out.insert("showDefs".into(), Value::Object(defs));
        if let Some(Value::Array(more)) = facts.get("locked") {
            locked.extend(more.iter().cloned());
        }
        let extras = profile_part(profile, "extras").and_then(Value::as_object);
        if extras.and_then(|e| e.get("animation_hold")).is_some_and(|v| !v.is_null()) {
            adjusted.push(json!("animationHold"));
        }
        if extras.is_some_and(|e| e.contains_key("show")) {
            adjusted.push(json!("show"));
        }
    }
    out.insert("adjusted".into(), Value::Array(adjusted));
    out.insert("locked".into(), Value::Array(locked));
    Ok(Value::Object(out))
}

fn is_int(v: &Value) -> bool {
    v.is_i64() || v.is_u64()
}

fn is_number(v: &Value) -> bool {
    v.is_number()
}

fn within(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64().is_some_and(|x| lo <= x && x <= hi)
}

fn not_acceptable(key: &str, value: &Value) -> Error {
    Error::value(format!("park setting {key}: {} is not acceptable", crate::text::python_repr(value)))
}

/// The editor's park setting changes (plugin key to value; `null` goes back to the playlist's) as a profile
/// change for `profiles::change_data`. `defaults` is the playlist's `[views]` over the option defaults; a value
/// equal to the playlist's leaves no key in the profile.
pub fn settings_changes(changes: &Table, defaults: &Table) -> Result<Table> {
    let mut out = Table::new();
    let mut views = Table::new();
    for (key, value) in changes {
        if key == "scripts" {
            let acceptable = match value {
                Value::Null | Value::Bool(_) => true,
                Value::Number(n) => n.as_f64().is_some_and(|f| f == 0.0 || f == 1.0),
                _ => false,
            };
            if !acceptable {
                return Err(Error::value(format!("park setting scripts: {} is not acceptable", crate::text::python_repr(value))));
            }
            out.insert("companions".into(), if value == &Value::Bool(false) { Value::Bool(false) } else { Value::Null });
            continue;
        }
        if PARK_EXTRAS.iter().any(|(k, _)| k == key) || key == "spots" || key == "showDefs" {
            event_change(&mut out, key, value)?;
            continue;
        }
        let Some((_, opt)) = PARK_SETTINGS.iter().find(|(k, _)| k == key) else {
            continue;
        };
        let opt = (*opt).to_owned();
        if value.is_null() {
            views.insert(opt, Value::Null);
            continue;
        }
        if key == "towers" || key == "rides" {
            let Value::Bool(wanted) = value else {
                return Err(not_acceptable(key, value));
            };
            let current = lookup(defaults, &opt)?;
            let on = if truthy(current) { whole(current)? } else { 0 } > 0;
            let set = if *wanted == on {
                Value::Null
            } else if !wanted {
                json!(0)
            } else if key == "towers" {
                json!(2)
            } else {
                json!(1)
            };
            views.insert(opt, set);
            continue;
        }
        let is_bool = value.is_boolean();
        let plain_number = |lo: f64, hi: f64| is_number(value) && !is_bool && within(value, lo, hi);
        let ok = match key.as_str() {
            "count" => is_int(value) && within(value, 1.0, 30.0),
            "zoomMin" | "zoomMax" => is_int(value) && within(value, -3.0, 3.0),
            "pan" => value.as_str() == Some("auto") || plain_number(0.0, 1.0),
            "panTolerance" => plain_number(50.0, 2000.0),
            "parkCap" => plain_number(10.0, 3600.0),
            "returnPan" | "events" => is_bool,
            "companionPans" => matches!(value.as_str(), Some("run" | "pause")),
            "showPan" => plain_number(0.0, 1.0),
            _ => false,
        };
        if (is_bool && key != "returnPan" && key != "events") || !ok {
            return Err(not_acceptable(key, value));
        }
        let same = defaults.get(&opt).is_some_and(|d| py_eq(value, d));
        views.insert(opt, if same { Value::Null } else { value.clone() });
    }
    if !views.is_empty() {
        out.insert("views".into(), Value::Object(views));
    }
    Ok(out)
}

fn section<'a>(out: &'a mut Table, name: &str) -> Result<&'a mut Table> {
    out.entry(name.to_owned())
        .or_insert_with(|| Value::Object(Table::new()))
        .as_object_mut()
        .ok_or_else(|| Error::value(format!("{name} is not a table")))
}

/// One of the editor's event settings into the profile change `out`: `animationHold` and `show` into
/// `[extras]`, `spots` into `[animation."<name>"]`, `showDefs` into `[show.<name>]`.
pub fn event_change(out: &mut Table, key: &str, value: &Value) -> Result<()> {
    let num = |v: Option<&Value>, lo: f64, hi: f64| v.is_some_and(|v| v.is_number() && !v.is_boolean() && within(v, lo, hi));
    let bad = || not_acceptable(key, value);
    match key {
        "animationHold" => {
            if !value.is_null() && !num(Some(value), 1.0, 600.0) {
                return Err(bad());
            }
            section(out, "extras")?.insert("animation_hold".into(), value.clone());
        }
        "show" => {
            if !value.is_null() && !value.is_string() {
                return Err(bad());
            }
            section(out, "extras")?.insert("show".into(), value.clone());
        }
        "spots" => {
            let spots = value.as_object().ok_or_else(bad)?;
            for (name, change) in spots {
                if change.is_null() {
                    section(out, "animation")?.insert(name.clone(), json!({"off": null, "hold": null}));
                    continue;
                }
                let change = change.as_object().ok_or_else(bad)?;
                if !change.keys().all(|k| k == "off" || k == "hold") {
                    return Err(bad());
                }
                let off = change.get("off").cloned().unwrap_or(Value::Null);
                let hold = change.get("hold").cloned().unwrap_or(Value::Null);
                if !matches!(off, Value::Null | Value::Bool(_)) || (!hold.is_null() && !num(Some(&hold), 1.0, 600.0)) {
                    return Err(bad());
                }
                section(out, "animation")?.insert(name.clone(), json!({"off": off, "hold": hold}));
            }
        }
        "showDefs" => {
            let defs = value.as_object().ok_or_else(bad)?;
            for (name, change) in defs {
                let table = change.as_object().ok_or_else(bad)?;
                if !table.keys().all(|k| k == "hold" || k == "view" || k == "path") {
                    return Err(bad());
                }
                if table.get("hold").is_some_and(|h| !h.is_null()) && !num(table.get("hold"), 1.0, 3600.0) {
                    return Err(bad());
                }
                if let Some(view) = table.get("view").filter(|v| !v.is_null()) {
                    let view = view.as_object().ok_or_else(bad)?;
                    for k in ["x", "y", "zoom", "rotation"] {
                        let (lo, hi) = (if k == "zoom" { -3.0 } else { 0.0 }, if k == "zoom" || k == "rotation" { 3.0 } else { 1000.0 });
                        let v = view.get(k);
                        let whole_number = v.and_then(Value::as_f64).is_some_and(|f| f.fract() == 0.0);
                        if !(num(v, lo, hi) && whole_number) {
                            return Err(bad());
                        }
                    }
                }
                if let Some(path) = table.get("path").filter(|p| !p.is_null()) {
                    let steps = path.as_array().ok_or_else(bad)?;
                    for q in steps {
                        let q = q.as_object().ok_or_else(bad)?;
                        if !num(q.get("ticks"), 0.0, 100_000.0) {
                            return Err(bad());
                        }
                    }
                }
                section(out, "show")?.insert(name.clone(), change.clone());
            }
        }
        _ => {}
    }
    Ok(())
}

/// The playlist's profiles with the editor's park settings (park key to `{profile, savedName, mapSize, set}`)
/// applied in memory, for a build that applies a live file not baked yet.
pub fn park_settings_profiles(park_props: Option<&Table>, defaults: &Table, park_profiles: &Table) -> Result<Table> {
    let mut out = park_profiles.clone();
    for (key, p) in park_props.into_iter().flatten() {
        let Some(set) = p.as_object().and_then(|p| p.get("set")).and_then(Value::as_object) else {
            continue;
        };
        let changes = settings_changes(set, defaults)?;
        let own = |k: &str| p.get(k).filter(|v| truthy(v));
        let named = own("profile").and_then(Value::as_str).filter(|stem| out.contains_key(*stem)).map(str::to_owned);
        let (stem, base) = match named {
            Some(stem) => {
                let base = out.get(&stem).and_then(Value::as_object).cloned().unwrap_or_default();
                (stem, base)
            }
            None => {
                let saved = own("savedName").and_then(Value::as_str).unwrap_or(key.as_str());
                let taken: HashSet<String> = out.keys().cloned().collect();
                let stem = profiles::new_stem(saved, &taken);
                let mut m = Table::new();
                m.insert("name".into(), json!(own("savedName").and_then(Value::as_str).unwrap_or("")));
                if let Some(size) = own("mapSize") {
                    m.insert("map".into(), size.clone());
                }
                let mut base = Table::new();
                base.insert("match".into(), Value::Object(m));
                (stem, base)
            }
        };
        let mut changed = profiles::change_data(&base, &Value::Object(changes))?;
        changed.insert("id".into(), json!(stem));
        changed.insert("source".into(), json!("live"));
        out.insert(stem, Value::Object(changed));
    }
    Ok(out)
}

/// The animation spots and shows a park's companions offer, with their settings, for the editor's Events list;
/// `None` when the park has neither.
#[allow(clippy::too_many_arguments)]
pub fn event_facts(
    defs: &Definitions,
    found: &[Companion],
    storage: &Value,
    saved_name: &str,
    track_all: &Track,
    profile: Option<&Value>,
    own_entry: &Table,
    opts: &Table,
) -> Result<Option<Value>> {
    if found.is_empty() {
        return Ok(None);
    }
    let mut names = HashSet::new();
    for c in found {
        names.insert(companions::metadata(&c.code, &c.label)?.name);
    }
    let merged = profiles::apply(profile, own_entry, true)?;
    let limit = match merged.get("animation_views") {
        None => Some(ANIMATION_VIEWS),
        Some(Value::Null) => None,
        Some(v) => Some(whole(v)?),
    };
    let profile = profile.filter(|p| truthy(p));
    let overrides = profile_part(profile, "animation").cloned().unwrap_or(Value::Null);
    let mut report = Vec::new();
    let mut plain = Vec::new();
    let own = SpotQuery { found, storage, park_name: saved_name, track: Some(track_all), limit, overrides: &overrides };
    companions::animation_spots(defs, &own, Some(&mut report))?;
    let bare = SpotQuery { overrides: &Value::Null, ..own };
    companions::animation_spots(defs, &bare, Some(&mut plain))?;
    let off_by_default: HashSet<&str> = plain
        .iter()
        .filter(|a| a.get("status").and_then(Value::as_str) == Some("off by default"))
        .filter_map(|a| a.get("name").and_then(Value::as_str))
        .collect();
    let own_anim = profile_part(profile, "animation").and_then(Value::as_object);
    let mut spots = Vec::new();
    for a in &report {
        let name = a.get("name").and_then(Value::as_str).ok_or_else(|| Error::value("an animation needs a name"))?;
        let status = a.get("status").and_then(Value::as_str).unwrap_or("");
        let own = own_anim.and_then(|m| m.get(name));
        let mut spot = Map::new();
        spot.insert("name".into(), json!(name));
        spot.insert("companion".into(), a.get("companion").cloned().unwrap_or(Value::Null));
        spot.insert("on".into(), json!(!status.starts_with("off")));
        spot.insert("offByDefault".into(), json!(off_by_default.contains(name)));
        spot.insert("status".into(), json!(status));
        if let Some(rest) = status.strip_prefix("view: ") {
            spot.insert("view".into(), json!(rest));
        }
        let cue = a.get("used").filter(|c| truthy(c)).or_else(|| a.get("cue"));
        if let Some(cue) = cue.filter(|c| truthy(c)) {
            spot.insert("cue".into(), cue.clone());
        }
        if let Some(hold) = own.and_then(|o| o.get("hold")) {
            spot.insert("hold".into(), float_value(float(hold)?));
        }
        spots.push(Value::Object(spot));
    }
    let own_shows = profile_part(profile, "show").and_then(Value::as_object);
    let mut show_names: Vec<&String> = defs.shows.keys().collect();
    show_names.sort();
    let mut shows = Vec::new();
    for n in show_names {
        let d = &defs.shows[n];
        let companion = d.get("companion").and_then(Value::as_str).unwrap_or_default();
        let park = d.get("park").filter(|p| !p.is_null());
        if !names.contains(companion) || park.is_some_and(|p| p.as_str() != Some(saved_name)) {
            continue;
        }
        let mut show = Map::new();
        show.insert("name".into(), json!(n));
        let hold = d.get("hold").filter(|h| truthy(h));
        show.insert("hold".into(), float_value(hold.map(float).transpose()?.unwrap_or(0.0)));
        show.insert("own".into(), json!(own_shows.is_some_and(|s| s.contains_key(n.as_str()))));
        if let Some(view) = d.get("view").filter(|v| truthy(v)).and_then(Value::as_object) {
            let kept: Map<String, Value> =
                ["x", "y", "zoom", "rotation"].iter().filter_map(|k| view.get(*k).map(|v| ((*k).to_owned(), v.clone()))).collect();
            show.insert("view".into(), Value::Object(kept));
        }
        if let Some(path) = d.get("path").filter(|p| truthy(p)) {
            show.insert("path".into(), path.clone());
        }
        shows.push(Value::Object(show));
    }
    if spots.is_empty() && shows.is_empty() {
        return Ok(None);
    }
    let hold = merged.get("animation_hold");
    let locked: Vec<Value> = PARK_EXTRAS.iter().filter(|(_, extra)| own_entry.contains_key(*extra)).map(|(k, _)| json!(k)).collect();
    Ok(Some(json!({
        "spots": spots,
        "shows": shows,
        "show": merged.get("show").filter(|s| truthy(s)).cloned().unwrap_or_else(|| json!("")),
        "animationHold": match hold { Some(h) if !h.is_null() => float_value(float(h)?), _ => Value::Null },
        "holdDefault": float_value(float(lookup(opts, "hold")?)?),
        "cueHold": float_value(match merged.get("cue_hold") { Some(v) => float(v)?, None => CUE_HOLD }),
        "locked": locked,
    })))
}

/// Writes the editor's park settings (playlist properties `parks`) into the parks' profiles in the user folder,
/// as the settings page does. Returns the names of the parks changed.
pub fn write_park_settings(playlist_path: &Path, props: &Value) -> Result<Vec<String>> {
    let Some(parks) = props.get("parks").and_then(Value::as_object).filter(|p| !p.is_empty()) else {
        return Ok(Vec::new());
    };
    let text = parkdata::pytext::read_file(playlist_path)?;
    let playlist = parse_playlist(&text)?;
    let defaults = merged_defaults(playlist.get("views"), None);
    let mut write = |path: &Path, data: &Table| -> parkdata::Result<()> {
        let value = Value::Object(data.clone());
        let mut text = None;
        if path.exists() {
            let old = fs::read_to_string(path)?;
            text = textkit::tomlwrite::patch(&old, &value).map_err(|e| parkdata::Error::value(e.to_string()))?;
            fs::copy(path, format!("{}.bak", path.display()))?;
        }
        let text = match text.filter(|t| !t.is_empty()) {
            Some(t) => t,
            None => textkit::tomlwrite::dumps(&value, "").map_err(|e| parkdata::Error::value(e.to_string()))?,
        };
        let temp = format!("{}.tmp", path.display());
        fs::write(&temp, text)?;
        fs::rename(&temp, path)?;
        Ok(())
    };
    let mut done = Vec::new();
    for (key, p) in parks {
        let Some(table) = p.as_object() else { continue };
        let Some(set) = table.get("set").and_then(Value::as_object) else { continue };
        let Some(saved) = table.get("savedName").filter(|s| truthy(s)).and_then(Value::as_str) else { continue };
        let changes = settings_changes(set, &defaults)?;
        if !changes.is_empty() {
            let park = ParkRef {
                profile: table.get("profile").and_then(Value::as_str).map(str::to_owned),
                saved_name: saved.to_owned(),
                map_size: match table.get("mapSize").filter(|s| truthy(s)).and_then(Value::as_array) {
                    Some(list) => list.clone(),
                    None => vec![json!(0), json!(0)],
                },
            };
            profiles::change(&park, &Value::Object(changes), &mut write, None)?;
            let shown = table.get("name").filter(|n| truthy(n)).and_then(Value::as_str).unwrap_or(key.as_str());
            done.push(shown.to_owned());
        }
    }
    Ok(done)
}

/// A playlist file's table.
pub fn parse_playlist(bytes: &[u8]) -> Result<Table> {
    let text = std::str::from_utf8(bytes).map_err(|e| Error::value(e.to_string()))?;
    Ok(profiles::parse_toml(text)?)
}
