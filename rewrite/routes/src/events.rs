//! Views on a park's companion animations and show, and where event views sit among the others.

use parkdata::companions::{self, Companion, SpotQuery, Track};
use parkdata::profiles::Definitions;
use parkdata::pyval::{to_float, to_int, truthy};
use serde_json::{json, Value};
use spots::occlusion::is_hidden;
use spots::scene::Map;

use crate::error::{Result, RouteError};
use crate::num::{modulo, round_to, trunc};
use crate::view::{Table, View};

const MAX_ZOOM: i64 = 3;
const ANIMATION_VIEWS: i64 = 4;
const CUE_WAIT: f64 = 30.0;
const CUE_HOLD: f64 = 5.0;
const CUE_MOVE: f64 = 4.0;

/// Closest zoom whose screen (about 30 tiles across at zoom 0) holds a spot's tiles with a margin of half
/// their size.
pub fn spot_zoom(tiles: &[(i64, i64)]) -> Result<i64> {
    let range = |f: fn(&(i64, i64)) -> i64| -> Result<i64> {
        let hi = tiles.iter().map(f).max().ok_or_else(|| RouteError::value("max() arg is an empty sequence"))?;
        let lo = tiles.iter().map(f).min().ok_or_else(|| RouteError::value("min() arg is an empty sequence"))?;
        Ok(hi - lo)
    };
    let span = range(|t| t.0)?.max(range(|t| t.1)?) + 1;
    let mut zoom = -2;
    while zoom < MAX_ZOOM && span as f64 * 1.5 > 30.0 * 2f64.powi(zoom as i32) {
        zoom += 1;
    }
    Ok(zoom)
}

/// What `companion_views` reads of a park and its playlist entry.
pub struct CompanionScene<'a> {
    pub entry: &'a Table,
    pub found: &'a [Companion],
    pub storage: &'a Value,
    pub park_name: &'a str,
    pub map: &'a Map,
    pub saved_rotation: i64,
    pub hold: f64,
    /// Visible track by (x, y, base height): the ride.
    pub track: &'a [((i64, i64, i64), i64)],
    pub track_all: Option<&'a Track>,
    pub show_pan: f64,
    pub cue_pan: f64,
}

fn tiles_of(spot: &Table) -> Result<Vec<(i64, i64)>> {
    let list = spot.get("tiles").and_then(Value::as_array).ok_or(RouteError::Missing("tiles"))?;
    list.iter()
        .map(|t| match t.as_array().map(Vec::as_slice) {
            Some([x, y]) => Ok((to_int(x)?, to_int(y)?)),
            _ => Err(RouteError::value("a tile is (x, y)")),
        })
        .collect()
}

fn ground_at(map: &Map, x: i64, y: i64) -> Result<u8> {
    map.ground_and_water(x, y).map(|(g, _)| g).map_err(|_| RouteError::value("surface index out of range"))
}

impl CompanionScene<'_> {
    /// x, y, z, rotation and zoom for a view on a spot's tiles.
    fn place(&self, spot: &Table, max_top: i64) -> Result<Table> {
        let tiles = tiles_of(spot)?;
        let (x0, x1) = (tiles.iter().map(|t| t.0).min(), tiles.iter().map(|t| t.0).max());
        let (y0, y1) = (tiles.iter().map(|t| t.1).min(), tiles.iter().map(|t| t.1).max());
        let (Some(x0), Some(x1), Some(y0), Some(y1)) = (x0, x1, y0, y1) else {
            return Err(RouteError::value("min() arg is an empty sequence"));
        };
        let ride = spot.get("ride").filter(|r| !r.is_null()).map(to_int).transpose()?;
        let mut bases: Vec<i64> = match ride {
            Some(ride) => self
                .track
                .iter()
                .filter(|&&((x, y, _), r)| r == ride && x0 <= x && x <= x1 && y0 <= y && y <= y1)
                .map(|&((_, _, b), _)| b)
                .collect(),
            None => Vec::new(),
        };
        if bases.is_empty() {
            for &(x, y) in &tiles {
                if let Some(index) = self.map.tile_index(x, y) {
                    bases.extend(self.map.tiles[index].elements.iter().map(|e| i64::from(e.base)));
                }
            }
        }
        bases.sort_unstable();
        let own = spot.get("z").filter(|z| truthy(z)).map(to_float).transpose()?;
        let z = match own {
            Some(z) => z,
            None => match bases.get(bases.len() / 2) {
                Some(&b) => b as f64 * 8.0,
                None => {
                    let mut ground: Vec<i64> = Vec::new();
                    for &(x, y) in &tiles {
                        ground.push(i64::from(ground_at(self.map, x, y)?));
                    }
                    ground.sort_unstable();
                    let n = ground.len();
                    let middle = if n % 2 == 1 { ground[n / 2] as f64 } else { (ground[n / 2 - 1] + ground[n / 2]) as f64 / 2.0 };
                    middle * 8.0
                }
            },
        };
        let top = z.floor() as i64;
        let mut best: Option<((usize, i64), i64)> = None;
        for r in 0..4 {
            let hidden = tiles.iter().filter(|&&(x, y)| is_hidden(self.map, x, y, top, r as u32, max_top, None)).count();
            let key = (hidden, modulo(r - self.saved_rotation, 4));
            if best.is_none_or(|(known, _)| key < known) {
                best = Some((key, r));
            }
        }
        let rotation = best.map_or(0, |(_, r)| r);
        let (cx, cy) = companions::centre(&tiles)?;
        let mut view = Table::new();
        view.insert("x".into(), json!(trunc(cx)));
        view.insert("y".into(), json!(trunc(cy)));
        view.insert("z".into(), json!(trunc(z)));
        view.insert("rotation".into(), json!(rotation));
        view.insert("zoom".into(), json!(spot_zoom(&tiles)?));
        Ok(view)
    }
}

fn float_entry(entry: &Table, key: &str, default: f64) -> Result<f64> {
    Ok(entry.get(key).map(to_float).transpose()?.unwrap_or(default))
}

/// Views on a park's companion animations (`animations = true`) and its show (`show`), flagged so the plugin
/// plays them as placed: animations after the other views, the show last.
pub fn companion_views(
    scene: &CompanionScene,
    defs: &Definitions,
    report: Option<&mut Vec<Value>>,
) -> Result<Vec<View>> {
    let entry = scene.entry;
    let max_top = scene.map.tiles.iter().map(|t| scene.map.tile_top(t)).max().unwrap_or(0);
    let mut views: Vec<View> = Vec::new();
    if entry.get("animations").is_some_and(truthy) {
        let limit = match entry.get("animation_views") {
            None => Some(ANIMATION_VIEWS),
            Some(Value::Null) => None,
            Some(v) => Some(to_int(v)?),
        };
        let overrides = entry.get("animation_overrides").cloned().unwrap_or(Value::Null);
        let query = SpotQuery {
            found: scene.found,
            storage: scene.storage,
            park_name: scene.park_name,
            track: scene.track_all,
            limit,
            overrides: &overrides,
        };
        for spot in companions::animation_spots(defs, &query, report)? {
            let own_hold = spot.get("hold").filter(|h| truthy(h)).map(to_float).transpose()?;
            let hold = match own_hold {
                Some(h) => h,
                None => float_entry(entry, "animation_hold", scene.hold)?,
            };
            let mut v = scene.place(&spot, max_top)?;
            v.insert("hold".into(), json!(hold));
            v.insert("animation".into(), spot.get("name").cloned().ok_or(RouteError::Missing("name"))?);
            for key in ["zoom", "rotation"] {
                if let Some(value) = spot.get(key).filter(|x| !x.is_null()) {
                    v.insert(key.into(), value.clone());
                }
            }
            let cue = spot.get("cue").filter(|c| truthy(c));
            if let (Some(Value::Object(cue)), true) = (cue, entry.get("animation_cues").is_none_or(truthy)) {
                let mut merged = Table::new();
                merged.insert("wait".into(), json!(float_entry(entry, "cue_wait", CUE_WAIT)?));
                merged.insert("ticks".into(), json!(0));
                merged.extend(cue.iter().map(|(k, x)| (k.clone(), x.clone())));
                let ticks = merged.get("ticks").map(to_float).transpose()?.unwrap_or(0.0);
                let base = match own_hold {
                    Some(h) => h,
                    None => float_entry(entry, "cue_hold", CUE_HOLD)?,
                };
                let still = base.max(ticks / 40.0 + 2.0);
                let travel = if scene.cue_pan > 0.0 { float_entry(entry, "cue_move", CUE_MOVE)? } else { 0.0 };
                let total = round_to(still + travel, 2);
                v.insert("cue".into(), Value::Object(merged));
                v.insert("hold".into(), json!(total));
                if travel != 0.0 {
                    v.insert("pan".into(), json!(round_to(travel / total, 4)));
                }
            }
            views.push(View::from_json(&Value::Object(v))?);
        }
    }
    if entry.get("show").is_some_and(truthy) {
        let show_name = entry.get("show").and_then(Value::as_str).ok_or_else(|| RouteError::value("show is a name"))?;
        let definition = companions::find_show(defs, show_name, scene.found, scene.park_name)?;
        let spot = definition.get("spot").and_then(Value::as_object);
        let mut v = match spot {
            Some(spot) => {
                let mut v = scene.place(spot, max_top)?;
                for key in ["zoom", "rotation"] {
                    if let Some(value) = spot.get(key) {
                        v.insert(key.into(), value.clone());
                    }
                }
                v
            }
            None => {
                let mut v = definition.get("view").and_then(Value::as_object).cloned().ok_or(RouteError::Missing("view"))?;
                let at = |k: &'static str| v.get(k).map(to_int).ok_or(RouteError::Missing(k))?.map_err(RouteError::from);
                let (x, y) = (at("x")?, at("y")?);
                let z = i64::from(ground_at(scene.map, x, y)?) * 8;
                v.insert("z".into(), json!(z));
                if let Some(path) = definition.get("path") {
                    let steps = path.as_array().ok_or_else(|| RouteError::value("path is a list"))?;
                    let mut out = Vec::new();
                    for p in steps {
                        let mut p = p.as_object().cloned().ok_or_else(|| RouteError::value("a path point is a table"))?;
                        let own = p.get("z").cloned().unwrap_or(json!(z));
                        p.insert("z".into(), own);
                        out.push(Value::Object(p));
                    }
                    v.insert("path".into(), Value::Array(out));
                    if scene.show_pan > 0.0 {
                        v.insert("pan".into(), json!(scene.show_pan));
                    }
                    if let Some(step) = definition.get("pathStep") {
                        v.insert("pathStep".into(), step.clone());
                    }
                }
                v
            }
        };
        if let Some(at) = entry.get("show_at") {
            v.insert("showAt".into(), json!(to_int(at)?));
        }
        let default_hold = definition.get("hold").ok_or(RouteError::Missing("hold"))?;
        let hold = match entry.get("show_hold") {
            Some(h) => to_float(h)?,
            None => to_float(default_hold)?,
        };
        let companion = definition.get("companion").and_then(Value::as_str).ok_or(RouteError::Missing("companion"))?;
        v.insert("hold".into(), json!(hold));
        v.insert("show".into(), json!({"action": companions::show_action(companion), "name": show_name}));
        views.push(View::from_json(&Value::Object(v))?);
    }
    Ok(views)
}

/// A value as Python's `str()` prints it.
fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => py_repr(other),
    }
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{s}'"),
        Value::Array(items) => format!("[{}]", items.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => format!("{{{}}}", m.iter().map(|(k, x)| format!("'{k}': {}", py_repr(x))).collect::<Vec<_>>().join(", ")),
        other => py_str(other),
    }
}

/// `%d` of a number.
fn whole(v: &Value) -> Result<i64> {
    Ok(to_float(v).map(trunc)?)
}

/// `%.0f` of a number: ties to even.
fn whole_float(v: &Value) -> Result<String> {
    Ok(format!("{:.0}", to_float(v)?))
}

/// A cue in a few words.
pub fn cue_text(cue: &Table) -> Result<String> {
    let get = |k: &str| cue.get(k).filter(|v| truthy(v));
    let what = if let Some(tick) = cue.get("tick") {
        let lead = match get("lead") {
            Some(l) => format!(" ({} s lead)", whole_float(l)?),
            None => String::new(),
        };
        format!("tick {}{}", whole(tick)?, lead)
    } else {
        let who = match get("cars").and_then(Value::as_array) {
            Some(cars) => format!("cars {}", cars.iter().map(py_str).collect::<Vec<_>>().join("/")),
            None => format!("ride {}", cue.get("ride").map_or_else(|| "None".to_owned(), py_str)),
        };
        let tiles = match get("tiles").and_then(Value::as_array) {
            Some(t) => t.iter().map(py_str).collect::<Vec<_>>().join(","),
            None => "any tile".to_owned(),
        };
        format!("{who} on {tiles}")
    };
    let ticks = cue.get("ticks").map_or(Ok(0), whole)?;
    let follows = match cue.get("follow") {
        Some(f) => format!(", follows ride {}", whole(f)?),
        None => String::new(),
    };
    let wait = match cue.get("wait") {
        Some(w) => format!(", wait {} s", whole_float(w)?),
        None => String::new(),
    };
    let cuts = if get("cut").is_some() { ", cuts in" } else { "" };
    Ok(format!("{what}, {ticks} ticks{follows}{wait}{cuts}"))
}

fn due_time(v: &View) -> Result<f64> {
    let cue = v.cue.as_ref().ok_or(RouteError::Missing("cue"))?;
    let tick = to_float(cue.get("tick").ok_or(RouteError::Missing("tick"))?)?;
    let lead = match cue.get("lead").filter(|l| truthy(l)) {
        Some(l) => to_float(l)?,
        None => 0.0,
    };
    Ok(tick / 40.0 - lead)
}

/// Lists each cut-in view where it is expected to play: after the route view that is on screen when its cue
/// first comes due, in time order. Only the listing changes.
pub fn place_cuts(views: &[View]) -> Result<Vec<View>> {
    let mut cuts: Vec<(f64, &View)> = Vec::new();
    for v in views.iter().filter(|v| v.is_cut()) {
        cuts.push((due_time(v)?, v));
    }
    cuts.sort_by(|p, q| p.0.partial_cmp(&q.0).unwrap_or(std::cmp::Ordering::Equal));
    if cuts.is_empty() {
        return Ok(views.to_vec());
    }
    let rest: Vec<&View> = views.iter().filter(|v| !v.is_cut()).collect();
    let mut starts: Vec<(i64, f64)> = Vec::new();
    let mut t = 0.0;
    for (i, v) in rest.iter().enumerate() {
        if v.in_route() {
            starts.push((i as i64, t));
            t += v.hold_time()?;
        }
    }
    let mut after: std::collections::BTreeMap<i64, Vec<&View>> = std::collections::BTreeMap::new();
    for (due, cut) in cuts {
        let fallback = starts.first().map_or(rest.len() as i64 - 1, |s| s.0);
        let k = starts.iter().filter(|(_, start)| *start <= due).map(|s| s.0).max().unwrap_or(fallback);
        after.entry(k).or_default().push(cut);
    }
    let mut out = Vec::new();
    for (i, v) in rest.iter().enumerate() {
        out.push((*v).clone());
        out.extend(after.get(&(i as i64)).into_iter().flatten().map(|c| (*c).clone()));
    }
    out.extend(after.get(&-1).into_iter().flatten().map(|c| (*c).clone()));
    Ok(out)
}

/// Moves each show view to its `showAt` index among the park's views (-1 the last, the default).
pub fn place_shows(views: &[View]) -> Vec<View> {
    let mut out: Vec<View> = views.iter().filter(|v| !v.has_show()).cloned().collect();
    for v in views.iter().filter(|v| v.has_show()) {
        let at = v.show_at.unwrap_or(-1);
        let len = out.len() as i64;
        let index = if at < 0 { len + 1 + at } else { at };
        out.insert(index.clamp(0, len) as usize, v.clone());
    }
    out
}
