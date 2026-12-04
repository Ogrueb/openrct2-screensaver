//! One park of a playlist resolved into its views: generated or listed, routed, timed and placed with the
//! companions' event views, or the editor's views where the park has an edit.

use std::collections::HashSet;
use std::io::Write;

use parkdata::companions::{self, Companion, Library, Track};
use parkdata::profiles;
use parkdata::pytext;
use parkdata::pyval::{to_float, to_int};
use parkread::park::ParkFile;
use routes::circuit::{circuit_order, route_metrics, route_stops};
use routes::events::{companion_views, place_cuts, place_shows, CompanionScene};
use routes::pans::{pan_speeds, pan_timing, park_duration, stretch_pans};
use routes::parkscene::{track_data, RideInfo, RideScene, RideTable};
use routes::placement::{bead_views, nudge_pans, Candidate, Levels};
use routes::rides::ride_pans;
use routes::View;
use serde_json::{json, Value};
use spots::exact::ExactSum;
use spots::pool::Pool;
use spots::scene::Map;
use viewgen::pyround::round_to;

use crate::assets::Assets;
use crate::bounds::{bounds_value, content_box, outside_content};
use crate::defaults::{random_route, static_motion, Layout, Table, AUTO_PAN, MAX_LOCATION, PAN_CHANGES};
use crate::edits::{park_key, slug, Edits};
use crate::error::{Error, Result};
use crate::park::{Park, Variant};
use crate::settings::{event_facts, park_settings};
use crate::text::{modulo, percent_g, python_repr, quoted, truthy};

const CHUNK_TILES: u32 = 0x30;
const CHUNK_PARK: u32 = 6;
const CHUNK_STORAGE: u32 = 0x38;
const GRID: i64 = 1001;
const LAST_OF_TILE: u8 = 0x80;
const KIND_TRACK: u8 = 2;

/// What a park is resolved against: the playlist's shared state.
pub struct Context<'a> {
    pub assets: &'a Assets,
    pub base_dir: &'a str,
    /// The `[views]` options over the defaults (and the command line's over those).
    pub defaults: &'a Table,
    pub layout: Layout,
    pub edits: &'a Edits,
    pub library: &'a Library,
    pub park_profiles: &'a Table,
    pub park_plugins: bool,
}

fn number(opts: &Table, key: &str) -> Result<f64> {
    Ok(to_float(opts.get(key).ok_or_else(|| Error::value(format!("missing option {key}")))?)?)
}

fn option<'a>(opts: &'a Table, key: &str) -> Result<&'a Value> {
    opts.get(key).ok_or_else(|| Error::value(format!("missing option {key}")))
}

fn text_is(v: Option<&Value>, word: &str) -> bool {
    v.and_then(Value::as_str) == Some(word)
}

/// The tile chunk's map size.
fn map_size(park: &ParkFile) -> Result<(i64, i64)> {
    let mut cursor = park.chunk(CHUNK_TILES).ok_or_else(|| Error::value("the park has no tile chunk"))?;
    Ok((i64::from(cursor.u32()?), i64::from(cursor.u32()?)))
}

/// The ride of every track element, hidden ones too: `(x, y, ride)`.
pub fn all_track(park: &ParkFile) -> Result<Track> {
    let mut cursor = park.chunk(CHUNK_TILES).ok_or_else(|| Error::value("the park has no tile chunk"))?;
    cursor.u32()?;
    cursor.u32()?;
    let n = u64::from(cursor.u32()?);
    let raw = cursor.take(n * 16);
    if (raw.len() as u64) < n * 16 {
        return Err(Error::value("tile chunk is truncated"));
    }
    let (mut track, mut tile) = (Track::new(), 0i64);
    for element in raw.chunks_exact(16) {
        if (element[0] & 0x3C) >> 2 == KIND_TRACK {
            track.insert((tile % GRID, tile / GRID, i64::from(u16::from_le_bytes([element[12], element[13]]))));
        }
        if element[1] & LAST_OF_TILE != 0 {
            tile += 1;
        }
    }
    Ok(track)
}

fn levels_of(pool: &Pool) -> Levels {
    pool.levels
        .iter()
        .map(|(zoom, candidates)| {
            let candidates = candidates
                .iter()
                .map(|c| Candidate {
                    score: c.score,
                    x: c.aim[0],
                    y: c.aim[1],
                    z: c.aim[2],
                    rotation: c.rotation.map(i64::from),
                    spot_score: c.spot_score,
                    seen: c.seen,
                    fill: c.fill,
                })
                .collect();
            (i64::from(*zoom), candidates)
        })
        .collect()
}

fn as_views(values: &[Value]) -> Result<Vec<View>> {
    values.iter().map(|v| Ok(View::from_json(v)?)).collect()
}

fn as_tables(views: &[View]) -> Vec<Table> {
    views
        .iter()
        .map(|v| match v.to_json() {
            Value::Object(t) => t,
            _ => Table::new(),
        })
        .collect()
}

/// What turning a listed, generated or drawn view into a finished one reads.
struct Placing<'a> {
    opts: &'a Table,
    layout: Layout,
    name: &'a str,
    saved_rotation: i64,
    saved_zoom: i64,
    map: &'a Map,
    found: &'a [Companion],
    saved_name: &'a str,
    assets: &'a Assets,
}

impl Placing<'_> {
    /// The plugin's views from views as listed, generated or drawn in the editor (`exact`: the camera's own
    /// position is kept).
    fn resolve(&self, views: &[Table], exact: bool) -> Result<Vec<View>> {
        let opts = self.opts;
        let mut resolved = Vec::new();
        for (i, v) in views.iter().enumerate() {
            let rotation_in = v.get("rotation").unwrap_or(option(opts, "rotation")?);
            let rotation = match rotation_in.as_str() {
                Some("keep") => self.saved_rotation,
                Some("cycle" | "auto") => modulo(self.saved_rotation + i as i64, 4),
                _ => to_int(rotation_in)?,
            };
            let zoom_in = v.get("zoom").unwrap_or(option(opts, "zoom")?);
            let zoom = if text_is(Some(zoom_in), "keep") { self.saved_zoom } else { to_int(zoom_in)? };
            let at = |key: &str| v.get(key).ok_or_else(|| Error::value(format!("a view needs {key}")));
            let (x, y) = if exact {
                (round_to(to_float(at("x")?)?, 2), round_to(to_float(at("y")?)?, 2))
            } else {
                (to_int(at("x")?)? as f64, to_int(at("y")?)? as f64)
            };
            let (lo, hi) = if exact && v.contains_key("z") { (-1001.0, 2002.0) } else { (0.0, 1001.0) };
            if !(lo <= x && x < hi && lo <= y && y < hi) {
                return Err(Error::value(format!("{}: view ({}, {}) is outside the map", self.name, percent_g(x), percent_g(y))));
            }
            if self.layout == Layout::Stock && !((0.0..=MAX_LOCATION as f64).contains(&x) && (0.0..=MAX_LOCATION as f64).contains(&y)) {
                return Err(Error::value(format!(
                    "{}: view ({}, {}) is beyond the stock title sequence limit of {MAX_LOCATION}; use the plugin layout",
                    self.name,
                    percent_g(x),
                    percent_g(y)
                )));
            }
            let z = match v.get("z") {
                Some(z) => to_int(z)?,
                None => i64::from(self.map.ground(x as i64, y as i64).ok_or_else(|| Error::value("view off the map"))?) * 8,
            };
            let hold = match v.get("hold") {
                Some(h) => to_float(h)?,
                None => number(opts, "hold")?,
            };
            let mut view = blank(x, y, z);
            view.rotation = Some(modulo(rotation, 4));
            view.zoom = Some(zoom);
            view.hold = Some(hold);
            let flag = |key: &str| v.get(key).is_some_and(truthy);
            if exact && flag("manual") {
                view.extra.insert("manual".into(), json!(true));
            }
            if flag("overview") {
                view.overview = Some(true);
            }
            let overview = flag("overview") && !exact;
            let pan_value = match v.get("pan") {
                Some(p) => to_float(p)?,
                None => number(opts, if overview { "overview_pan" } else { "pan" })?,
            };
            if !(0.0..=1.0).contains(&pan_value) {
                return Err(Error::value(format!("{}: pan must be between 0 and 1", self.name)));
            }
            if pan_value > 0.0 {
                view.pan = Some(pan_value);
                let key = if overview { "overview_pan_changes" } else { "pan_changes" };
                let changes = v.get("panChanges").or_else(|| v.get("pan_changes")).unwrap_or(option(opts, key)?);
                let changes_text = changes.as_str().filter(|c| PAN_CHANGES.contains(c));
                match changes_text {
                    Some(c) if !(overview && c == "off") => {
                        if c != "end" {
                            view.pan_changes = Some(c.to_owned());
                        }
                    }
                    _ => {
                        return Err(Error::value(format!(
                            "{}: pan_changes must be \"start\", \"end\" or (not for overviews) \"off\"",
                            self.name
                        )))
                    }
                }
                if opts.get("inertia").is_some_and(truthy) {
                    view.extra.insert("inertia".into(), json!(true));
                }
                let threshold = match v.get("zoomThreshold").or_else(|| v.get("zoom_threshold")) {
                    Some(t) => to_float(t)?,
                    None => number(opts, "zoom_threshold")?,
                };
                if threshold > 0.0 {
                    view.zoom_threshold = Some(threshold);
                }
            }
            if flag("fixed") {
                view.fixed = Some(true);
            }
            if flag("bead") {
                view.bead = Some(true);
            }
            if let Some(ride) = v.get("ride") {
                view.extra.insert("_leg".into(), ride.clone());
            }
            if let Some(animation) = v.get("animation") {
                view.animation = Some(match animation {
                    Value::String(s) => s.clone(),
                    other => python_repr(other),
                });
            }
            if let Some(show) = v.get("show") {
                let wanted = show.as_str().ok_or_else(|| Error::value("a show is named by a string"))?;
                let definition = companions::find_show(&self.assets.definitions, wanted, self.found, self.saved_name)?;
                let companion = definition.get("companion").and_then(Value::as_str).unwrap_or_default();
                let mut table = Table::new();
                table.insert("action".into(), json!(companions::show_action(companion)));
                table.insert("name".into(), show.clone());
                view.show = Some(table);
            }
            if let Some(why) = v.get("why") {
                view.why = Some(why.as_object().cloned().ok_or_else(|| Error::value("why is a table"))?);
            }
            resolved.push(view);
        }
        Ok(resolved)
    }
}

fn blank(x: f64, y: f64, z: i64) -> View {
    View { x, y, z, ..routes::placement::blank_view() }
}

fn by_hold(views: &[View]) -> Result<f64> {
    let mut holds = Vec::new();
    for v in views.iter().filter(|v| v.in_route()) {
        holds.push(v.hold_time()?);
    }
    Ok(round_to(holds.into_iter().exact_sum(), 1))
}

fn count_in(why: Option<&Table>, key: &str) -> usize {
    why.and_then(|w| w.get(key)).and_then(Value::as_array).map_or(0, Vec::len)
}

/// The opts as the stages that take typed options read them.
fn typed_opts(opts: &Table) -> Result<routes::Opts> {
    Ok(routes::Opts::from_json(&Value::Object(opts.clone()))?)
}

/// The generated views of a park, with the pool they were picked from; `None` where no method applies.
struct Generated {
    views: Vec<View>,
    pool: Option<Pool>,
}

fn generate(map: &Map, opts: &Table) -> Result<Generated> {
    let method = option(opts, "method")?;
    match method.as_str() {
        Some("spots") => {
            let view_opts = viewgen::ViewOptions::from_json(&Value::Object(opts.clone()))?;
            match viewgen::generate::spot_views(map, &view_opts, None)? {
                Some(g) => {
                    let views = g.views.iter().map(|v| Ok(View::from_json(&serde_json::to_value(v)?)?)).collect::<Result<_>>()?;
                    Ok(Generated { views, pool: Some(g.pool) })
                }
                None => Ok(Generated { views: Vec::new(), pool: None }),
            }
        }
        Some("grid") => {
            let found = viewgen::grid::grid_views(map, to_int(option(opts, "cell")?)?, to_int(option(opts, "count")?)?, number(opts, "min_score")?);
            Ok(Generated { views: found.iter().map(|g| blank(g.x as f64, g.y as f64, g.z)).collect(), pool: None })
        }
        _ => Err(Error::value(format!(
            "unknown view method {} (known: spots, grid)",
            match method {
                Value::String(s) => quoted(s),
                other => python_repr(other),
            }
        ))),
    }
}

/// Resolves one park of a playlist: reads it, matches its profile, generates or takes its views, routes and
/// times them, and gathers what the editor and the plugin need. Prints what the build says on standard output
/// to `out`.
pub fn resolve_park(entry_in: &Table, index: usize, cx: &Context, out: &mut dyn Write) -> Result<Park> {
    let file = entry_in.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("a park entry needs a file"))?;
    let path = pytext::join(cx.base_dir, file);
    let key = park_key(entry_in)?;
    let (member, data) = parkdata::parkinfo::read_park_bytes(&path, entry_in.get("member").and_then(Value::as_str))?;
    let park = ParkFile::parse(&data)?;
    let saved_name = park.chunk(CHUNK_PARK).ok_or_else(|| Error::value("the park has no park chunk"))?.string()?;
    let interface = park.interface()?.ok_or_else(|| Error::value("the park has no interface chunk"))?;
    let (saved_rotation, saved_zoom) = (i64::from(interface.rotation), i64::from(interface.zoom));
    let size = map_size(&park)?;
    let entry_value = Value::Object(entry_in.clone());
    let profile = profiles::find(cx.park_profiles, &entry_value, &saved_name, &[json!(size.0), json!(size.1)], pytext::basename(file))?;
    let own_views: HashSet<String> = match entry_in.get("views") {
        Some(Value::Object(m)) => m.keys().cloned().collect(),
        _ => HashSet::new(),
    };
    let mut entry = profiles::apply(profile, entry_in, cx.park_plugins)?;
    let name = match entry.get("name").filter(|n| truthy(n)) {
        Some(n) => n.as_str().ok_or_else(|| Error::value("a name is a string"))?.to_owned(),
        None => parkdata::parkinfo::display_name(&cx.assets.catalogue, &saved_name, &path, Some(&member), None)?.0,
    };
    let (author, author_note) = credit(&cx.assets.catalogue, &entry, &path, &member, &saved_name)?;

    let mut opts = cx.defaults.clone();
    match entry.get("views") {
        Some(Value::Object(own)) => opts.extend(own.iter().map(|(k, v)| (k.clone(), v.clone()))),
        Some(other) if truthy(other) => return Err(Error::value("views is not a table")),
        _ => {}
    }
    opts.insert("saved_rotation".into(), json!(saved_rotation));
    let chosen = opts.clone();
    if text_is(opts.get("route"), "random") {
        opts.extend(random_route());
    }
    match opts.get("motion").and_then(Value::as_str) {
        Some("static") => opts.extend(static_motion()),
        Some("pans") => {}
        _ => return Err(Error::value(format!("{name}: motion must be \"pans\" or \"static\""))),
    }
    if text_is(opts.get("pan"), "auto") {
        opts.insert("pan".into(), json!(AUTO_PAN));
        opts.insert("pan_timing".into(), json!(true));
    }
    if !matches!(opts.get("companion_pans").and_then(Value::as_str), Some("run" | "pause")) {
        return Err(Error::value(format!("{name}: companion_pans must be \"run\" or \"pause\"")));
    }
    if entry.get("companions") == Some(&json!([])) {
        opts.insert("events".into(), json!(false));
    }
    if !opts.get("events").is_some_and(truthy) {
        entry.insert("animations".into(), json!(false));
        entry.insert("show".into(), Value::Null);
    }
    if !opts.get("pan_changes").and_then(Value::as_str).is_some_and(|c| PAN_CHANGES.contains(&c)) {
        return Err(Error::value(format!("{name}: pan_changes must be \"start\", \"end\" or \"off\"")));
    }
    let activity = option(&opts, "track_activity")?;
    let still_track = if text_is(Some(activity), "all") {
        None
    } else if text_is(Some(activity), "moving") {
        Some(0.0)
    } else {
        Some(to_float(activity)?)
    };
    let map = viewgen::source::load_map(&park, still_track, text_is(opts.get("large_scenery"), "object"))?;
    let track = track_data(&park)?.unwrap_or_default();
    let ropts = typed_opts(&opts)?;
    let box_bounds = spots::bounds::content_bounds(&map)?;

    let explicit = entry.get("view").filter(|v| truthy(v));
    let mut variants: Vec<Vec<View>> = Vec::new();
    let mut reversed_orders: Vec<bool> = vec![false];
    let (listed, source): (Option<Vec<Table>>, String) = match explicit {
        Some(Value::Array(items)) => {
            let tables: Result<Vec<Table>> = items
                .iter()
                .map(|v| v.as_object().cloned().ok_or_else(|| Error::value("a view is a table")))
                .collect();
            (Some(tables?), "explicit".to_owned())
        }
        Some(_) => return Err(Error::value("view is not a list of tables")),
        None => {
            let source = opts.get("method").and_then(Value::as_str).unwrap_or_default().to_owned();
            let mut made = generate(&map, &opts)?;
            let pool = made.pool.take();
            let vehicles: Vec<[i64; 6]> =
                park.vehicles()?.unwrap_or_default().iter().map(|v| [v.0, v.1, v.2, v.3, v.4, v.5].map(i64::from)).collect();
            let info: RideTable = park
                .rides()?
                .unwrap_or_default()
                .into_iter()
                .map(|(id, r)| (i64::from(id), RideInfo { status: i64::from(r.status), name: r.name }))
                .collect();
            let scene = RideScene { map: &map, rides: &track.rides, pieces: &track.pieces, vehicles: &vehicles, info: &info, water: true };
            let rasters = pool.as_ref().and_then(|p| p.rasters.as_ref());
            let area = box_bounds.as_ref().map(content_box);
            let mut views = ride_pans(&mut made.views, &scene, area.as_ref(), &ropts, rasters)?;
            match opts.get("only").and_then(Value::as_str) {
                Some("rides") => views.retain(|v| v.is_overview() || v.ride.is_some()),
                Some("all") => {}
                _ => return Err(Error::value(format!("{name}: only must be \"all\" or \"rides\""))),
            }
            match opts.get("route").and_then(Value::as_str) {
                // grid views carry no zoom or angle to price pans by: they keep their pick order
                Some("circuit") if source != "spots" => {}
                Some("circuit") => views = circuit_order(&mut views, &ropts)?,
                Some("picks" | "random") => {
                    if opts.get("circuit_reverse").is_some_and(truthy) && views.len() > 2 {
                        let reversed: Vec<Value> = std::iter::once(&views[0]).chain(views[1..].iter().rev()).map(View::to_json).collect();
                        views[0].extra.insert("_variants".into(), json!([reversed]));
                        views[0].extra.insert("_reversed".into(), json!([true]));
                    }
                }
                _ => return Err(Error::value(format!("{name}: route must be \"circuit\", \"random\" or \"picks\""))),
            }
            let mut extra_orders: Vec<Vec<View>> = Vec::new();
            if let Some(head) = views.first_mut() {
                head.extra.shift_remove("_pool");
                if let Some(Value::Array(lists)) = head.extra.shift_remove("_variants") {
                    for list in lists {
                        let items = list.as_array().ok_or_else(|| Error::value("a variant is a list"))?;
                        extra_orders.push(as_views(items)?);
                    }
                }
                if let Some(Value::Array(flags)) = head.extra.shift_remove("_reversed") {
                    reversed_orders.extend(flags.iter().map(truthy));
                }
            }
            reversed_orders.resize(extra_orders.len() + 1, false);
            variants.push(views);
            for mut order in extra_orders {
                for v in &mut order {
                    for key in ["_pool", "_variants", "_reversed"] {
                        v.extra.shift_remove(key);
                    }
                }
                variants.push(order);
            }
            let levels = pool.as_ref().map(levels_of);
            for variant in &mut variants {
                let mut copies: Vec<View> = variant
                    .iter()
                    .map(|v| {
                        let mut v = v.clone();
                        v.why = Some(v.why.take().unwrap_or_default());
                        v
                    })
                    .collect();
                nudge_pans(&mut copies, rasters, &ropts)?;
                *variant = bead_views(&mut copies, levels.as_ref(), &ropts)?;
            }
            (None, source)
        }
    };

    let found = companions::find(&Value::Object(entry.clone()), cx.base_dir)?;
    let storage: Value = match park.chunk(CHUNK_STORAGE) {
        Some(mut chunk) => serde_json::from_str(&chunk.string()?)?,
        None => json!({}),
    };
    let track_all = all_track(&park)?;
    let found = companions::complete(&found, cx.library, &storage, Some(&track_all), &Value::Object(entry.clone()))?;
    let facts = match event_facts(&cx.assets.definitions, &found, &storage, &saved_name, &track_all, profile, entry_in, &opts) {
        Ok(facts) => facts,
        Err(e) => {
            let shown = entry.get("name").filter(|n| truthy(n)).and_then(Value::as_str).unwrap_or(&saved_name);
            writeln!(out, "  {shown}: no event settings for the editor: {e}")?;
            None
        }
    };
    let mut companion_settings = profiles::companion_settings(profile)?;
    if text_is(opts.get("companion_pans"), "pause") {
        if let Value::Object(table) = &mut companion_settings {
            for c in &found {
                let name = companions::metadata(&c.code, &c.label)?.name;
                let slot = table.entry(name).or_insert_with(|| json!({}));
                if let Value::Object(settings) = slot {
                    settings.entry("pause").or_insert(json!(true));
                }
            }
        }
    }
    let visible_track: Vec<((i64, i64, i64), i64)> =
        if entry.get("animations").is_some_and(truthy) { track.rides.iter().cloned().collect() } else { Vec::new() };
    let placing = Placing {
        opts: &opts,
        layout: cx.layout,
        name: &name,
        saved_rotation,
        saved_zoom,
        map: &map,
        found: &found,
        saved_name: &saved_name,
        assets: cx.assets,
    };
    let generated = listed.is_none();
    let hold = number(&opts, "hold")?;
    let show_pan = number(&opts, "show_pan")?;
    let pan = number(&opts, "pan")?;
    let events_for = |report: Option<&mut Vec<Value>>| -> Result<Vec<View>> {
        let scene = CompanionScene {
            entry: &entry,
            found: &found,
            storage: &storage,
            park_name: &saved_name,
            map: &map,
            saved_rotation,
            hold,
            track: &visible_track,
            track_all: Some(&track_all),
            show_pan,
            cue_pan: pan,
        };
        Ok(companion_views(&scene, &cx.assets.definitions, report)?)
    };

    let mut animations: Vec<Value> = Vec::new();
    let mut timed: Vec<(Vec<View>, (usize, f64))> = Vec::new();
    let orders: Vec<Vec<Table>> = match &listed {
        Some(tables) => vec![tables.clone()],
        None => variants.iter().map(|v| as_tables(v)).collect(),
    };
    for (i, order) in orders.iter().enumerate() {
        let mut d = placing.resolve(order, false)?;
        d.extend(events_for(if i == 0 { Some(&mut animations) } else { None })?);
        let mut d = if generated { route_stops(&mut d, &ropts)? } else { d };
        d = place_shows(&d);
        let mut stretched = (0, 0.0);
        if generated {
            d = pan_timing(&mut d, &ropts)?;
            stretched = stretch_pans(&mut d, &ropts)?;
            park_duration(&mut d, &ropts)?;
            d = place_cuts(&d)?;
        }
        timed.push((d, stretched));
    }
    let (defaults, stretched) = timed.first().cloned().ok_or_else(|| Error::value("a park has no views"))?;
    let alternatives = timed[1..]
        .iter()
        .enumerate()
        .map(|(i, (d, _))| {
            Ok(Variant { views: d.clone(), park_time: by_hold(d)?, reverse: generated && reversed_orders.get(i + 1).copied().unwrap_or(false) })
        })
        .collect::<Result<Vec<_>>>()?;
    let unpinned: Vec<&View> = defaults.iter().filter(|v| v.in_route()).collect();
    let edited = cx.edits.get(&key).filter(|e| truthy(e));
    let mut edited_views: Option<Vec<View>> = None;
    if let Some(edit) = edited {
        let tables = edit.get("views").and_then(Value::as_array).ok_or_else(|| Error::value("an edit needs views"))?;
        let mut kept = Vec::new();
        for v in tables {
            let t = v.as_object().ok_or_else(|| Error::value("a view is a table"))?;
            if !(t.get("animation").is_some_and(truthy) || t.get("show").is_some_and(truthy) || t.get("cue").is_some_and(truthy)) {
                kept.push(t.clone());
            }
        }
        let drawn = placing.resolve(&kept, true)?;
        let extra = if drawn.is_empty() { Vec::new() } else { events_for(None)? };
        edited_views = Some(if extra.is_empty() {
            drawn
        } else {
            let mut all = drawn;
            all.extend(extra);
            let mut routed = route_stops(&mut all, &ropts)?;
            routed = place_shows(&routed);
            place_cuts(&routed)?
        });
    }
    let bounds = if opts.get("fit").is_some_and(truthy) { box_bounds.as_ref().map(bounds_value) } else { None };
    let mut warnings: Vec<String> = author_note.into_iter().collect();
    if entry.get("animations").is_some_and(truthy) {
        let names: HashSet<&str> = animations.iter().filter_map(|a| a.get("name").and_then(Value::as_str)).collect();
        let mut unknown: Vec<&String> = match entry.get("animation_overrides") {
            Some(Value::Object(m)) => m.keys().filter(|k| !names.contains(k.as_str())).collect(),
            _ => Vec::new(),
        };
        unknown.sort();
        for u in unknown {
            warnings.push(format!(
                "profile changes animation {}, which the park's companions don't have (see --animations)",
                parkdata::pyjson::dumps(&json!(u))
            ));
        }
    }
    if let Some(area) = &box_bounds {
        let explicit_views: &[View] = if listed.is_some() { &defaults } else { &[] };
        let editor: Vec<&View> = match (&edited_views, edited) {
            (Some(vs), Some(_)) => vs.iter().filter(|v| v.animation.is_none() && v.show.is_none()).collect(),
            _ => Vec::new(),
        };
        for (label, shown) in [("view", explicit_views.iter().collect::<Vec<_>>()), ("editor view", editor)] {
            for (i, v) in shown.iter().enumerate() {
                if !v.is_overview() && outside_content(v.x, v.y, v.z, v.rotation()?, area) {
                    warnings.push(format!("{label} {} at ({}, {}) looks outside the park's content", i + 1, percent_g(v.x), percent_g(v.y)));
                }
            }
        }
    }
    let first_why = defaults.first().and_then(|v| v.why.as_ref());
    let shown_views = edited_views.as_ref().unwrap_or(&defaults);
    let scripts = if profile.and_then(|p| p.get("companions")) == Some(&json!(false)) {
        Some(false)
    } else if found.is_empty() {
        None
    } else {
        Some(true)
    };
    let events = if !chosen.get("events").is_some_and(truthy) {
        Some(false)
    } else if !animations.is_empty() || defaults.iter().any(View::has_show) {
        Some(true)
    } else {
        None
    };
    let settings = park_settings(&chosen, profile, &own_views, &saved_name, size, scripts, events, facts.as_ref())?;
    let source_name = if edited_views.is_some() { "editor".to_owned() } else { source.clone() };
    let count = to_int(option(&opts, "count")?)?;
    let base_views = to_int(option(&opts, "base_views")?)?;
    let view_count = if text_is(opts.get("only"), "rides") {
        unpinned.len() as i64
    } else if source == "spots" {
        (unpinned.len() as i64).max(base_views)
    } else if !generated {
        unpinned.len() as i64
    } else {
        count
    };
    let park_time = if source == "spots" { Some(by_hold(&defaults)?) } else { None };
    let result = Park {
        key,
        name: name.clone(),
        author,
        member,
        data,
        saved_rotation,
        profile: profile.and_then(|p| p.get("id")).and_then(Value::as_str).map(str::to_owned),
        warnings,
        stretched,
        beads: (count_in(first_why, "beads"), defaults.iter().filter(|v| v.is_bead()).count()),
        nudged: count_in(first_why, "nudges"),
        timing: first_why.and_then(|w| w.get("timing")).cloned(),
        rides: count_in(first_why, "rides"),
        variants: alternatives,
        pan_tolerance: [number(&opts, "pan_tolerance")?, number(&opts, "pan_tolerance_step")?],
        return_pan: opts.get("return_pan").is_some_and(truthy),
        pans: pan_speeds(shown_views, &ropts)?,
        route: route_metrics(shown_views)?,
        animations,
        saved_name: saved_name.clone(),
        map_size: size,
        has_storage: truthy(&storage),
        settings,
        companions: found.clone(),
        companion_camera: entry.get("companion_camera").is_some_and(truthy),
        companion_settings,
        file_name: format!("{:02}-{}.park", index + 1, slug(&name, 40)),
        views: shown_views.clone(),
        default_views: edited_views.as_ref().map(|_| defaults.clone()),
        source: source_name,
        view_screen: edited.and_then(|e| e.get("screen")).cloned(),
        bounds,
        content_box: box_bounds.as_ref().map(bounds_value),
        view_count,
        park_time,
        load: None,
    };
    Ok(result)
}

/// The builders for the caption's byline, and a note when there are none to credit.
fn credit(
    catalogue: &parkdata::nedesigns::Catalogue,
    entry: &Table,
    path: &str,
    member: &str,
    saved_name: &str,
) -> Result<(Option<String>, Option<String>)> {
    match entry.get("author") {
        Some(Value::Bool(false)) => return Ok((None, None)),
        Some(v) if truthy(v) => {
            let text = match v {
                Value::String(s) => s.clone(),
                other => python_repr(other),
            };
            return Ok((Some(text), None));
        }
        _ => {}
    }
    let found = parkdata::parkinfo::download_authors(catalogue, path, Some(member), Some(saved_name))?;
    if !found.is_empty() {
        let joined = found.join(", ");
        let note = format!("builders not in the playlist; from the NE catalog or the file name: {joined}");
        return Ok((Some(joined), Some(note)));
    }
    if !path.contains("screensaver/library/added/") {
        let note = "no builders: none in the playlist, and the file matches nothing in the NE catalog (the caption shows the name alone)";
        return Ok((None, Some(note.to_owned())));
    }
    Ok((None, None))
}
