//! The check's call driver for the generator's build: tagged arguments in, tagged answers out.
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::path::Path;

use parkdata::companions::{Companion, Library, LibraryEntry, Meta, Track};
use parkread::park::{Scene, Stack};
use pipeline::assets::Assets;
use pipeline::build::{self, Request};
use pipeline::park::Park;
use pipeline::{bounds, edits, gallery, playlist, props, script, settings, survey, Layout, Table};
use rctcall::serde_json::{json, Map, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use routes::View;

type Res<T> = Result<T, Failure>;

fn raised(what: impl std::fmt::Display) -> Failure {
    Failure::Raised(what.to_string())
}

/// Tagged JSON as plain JSON: tuples and sets as lists, dicts with string keys as objects.
fn plain(v: &Value) -> Value {
    if tagged::is_tagged(v) {
        if let Some(items) = tagged::items(v) {
            return Value::Array(items.iter().map(plain).collect());
        }
        if let Some(pairs) = tagged::pairs(v).filter(|p| p.iter().all(|(k, _)| k.is_string())) {
            return Value::Object(pairs.into_iter().map(|(k, x)| (k.as_str().unwrap_or_default().to_owned(), plain(x))).collect());
        }
        return v.clone();
    }
    match v {
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), plain(x))).collect()),
        other => other.clone(),
    }
}

fn text(v: &Value) -> Res<&str> {
    tagged::text(v).ok_or_else(|| raised(format!("not a string: {v}")))
}

fn opt_text(v: &Value) -> Res<Option<&str>> {
    if v.is_null() {
        Ok(None)
    } else {
        text(v).map(Some)
    }
}

fn int(v: &Value) -> Res<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).ok_or_else(|| raised("not an integer")),
        Value::Bool(b) => Ok(i64::from(*b)),
        _ => Err(raised(format!("not an integer: {v}"))),
    }
}

fn num(v: &Value) -> Res<f64> {
    tagged::float(v).ok_or_else(|| raised(format!("not a number: {v}")))
}

fn truth(v: &Value) -> bool {
    parkdata::pyval::truthy(v)
}

fn table(v: &Value) -> Res<Table> {
    match plain(v) {
        Value::Object(m) => Ok(m),
        _ => Err(raised(format!("not a dict: {v}"))),
    }
}

fn opt_table(v: &Value) -> Res<Option<Table>> {
    if v.is_null() {
        Ok(None)
    } else {
        table(v).map(Some)
    }
}

fn list(v: &Value) -> Res<Vec<Value>> {
    match plain(v) {
        Value::Array(a) => Ok(a),
        _ => Err(raised(format!("not a list: {v}"))),
    }
}

fn pair(v: &Value) -> Res<(f64, f64)> {
    match tagged::items(v).map(Vec::as_slice) {
        Some([a, b]) => Ok((num(a)?, num(b)?)),
        _ => Err(raised("not a pair")),
    }
}

fn tuple_of(v: &Value) -> Res<Vec<i64>> {
    tagged::items(v).ok_or_else(|| raised("not a tuple"))?.iter().map(int).collect()
}

fn answer(v: Value) -> Res<Answer> {
    Ok(Answer::of(v))
}

fn park_from(v: &Value) -> Res<Park> {
    let mut park: Park = rctcall::serde_json::from_value(plain(v)).map_err(raised)?;
    park.data = match v.get("data") {
        Some(d) if !d.is_null() => tagged::bytes(d).map_err(raised)?,
        _ => Vec::new(),
    };
    Ok(park)
}

fn park_value(park: &Park) -> Res<Value> {
    let mut value = rctcall::serde_json::to_value(park).map_err(raised)?;
    if let Value::Object(m) = &mut value {
        m.insert("data".into(), tagged::bytes_value(&park.data));
    }
    Ok(value)
}

fn companion_pairs(v: &Value) -> Res<Vec<Companion>> {
    let mut found = Vec::new();
    for item in tagged::items(v).ok_or_else(|| raised("not a list of companions"))? {
        match tagged::items(item).map(Vec::as_slice) {
            Some([label, code]) => found.push(Companion { label: text(label)?.to_owned(), code: text(code)?.to_owned() }),
            _ => return Err(raised("a companion is a (label, code) pair")),
        }
    }
    Ok(found)
}

fn library_from(v: &Value) -> Res<Library> {
    let mut lib = Library::new();
    if v.is_null() {
        return Ok(lib);
    }
    for (name, entry) in tagged::pairs(v).ok_or_else(|| raised("not a library"))? {
        let parts = tagged::items(entry).ok_or_else(|| raised("a library entry is a tuple"))?;
        let [label, code, meta] = parts.as_slice() else {
            return Err(raised("a library entry has three parts"));
        };
        let meta = table(meta)?;
        let field = |k: &str| meta.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        lib.insert(
            text(&name)?.to_owned(),
            LibraryEntry {
                companion: Companion { label: text(label)?.to_owned(), code: text(code)?.to_owned() },
                meta: Meta {
                    name: field("name"),
                    version: field("version"),
                    kind: meta.get("type").and_then(Value::as_str).map(str::to_owned),
                    target_api_version: meta.get("targetApiVersion").and_then(Value::as_i64),
                },
            },
        );
    }
    Ok(lib)
}

fn library_value(lib: &Library) -> Value {
    Value::Object(
        lib.iter().map(|(name, e)| (name.clone(), tagged::tuple(vec![json!(e.companion.label), json!(e.companion.code), e.meta.to_value()]))).collect::<Map<_, _>>(),
    )
}

fn views_from(v: &Value) -> Res<Vec<View>> {
    list(v)?.iter().map(|x| View::from_json(x).map_err(raised)).collect()
}

fn views_value(views: &[View]) -> Value {
    Value::Array(views.iter().map(View::to_json).collect())
}

/// The scene a `content_bounds` call describes: per tile the elements and heights of the Python's tables.
fn scene_from(counts: &Value, heights: &Value, surface: &Value) -> Res<Scene> {
    let mut stacks = Vec::new();
    let heights: Vec<(Value, &Value)> = tagged::pairs(heights).ok_or_else(|| raised("heights is a dict"))?;
    let by_tile: Vec<(Vec<i64>, &Value)> = heights.iter().map(|(k, v)| Ok((tuple_of(k)?, *v))).collect::<Res<_>>()?;
    for (tile, _) in tagged::pairs(counts).ok_or_else(|| raised("counts is a dict"))? {
        let tile = tuple_of(&tile)?;
        let (_, entry) = by_tile.iter().find(|(t, _)| *t == tile).ok_or_else(|| raised("a counted tile has no heights"))?;
        let parts = tagged::items(entry).ok_or_else(|| raised("heights entry"))?;
        let [sum, top, pieces] = parts.as_slice() else {
            return Err(raised("a heights entry has three parts"));
        };
        let byte = |v: &Value| u8::try_from(int(v)?).map_err(raised);
        let mut found = Vec::new();
        for piece in tagged::items(pieces).ok_or_else(|| raised("pieces"))? {
            let p = tuple_of(piece)?;
            match p.as_slice() {
                [a, b, c] => found.push((u8::try_from(*a).map_err(raised)?, u8::try_from(*b).map_err(raised)?, u8::try_from(*c).map_err(raised)?)),
                _ => return Err(raised("a piece has three parts")),
            }
        }
        stacks.push(Stack {
            tile: usize::try_from(tile[1] * 1001 + tile[0]).map_err(raised)?,
            base_sum: u32::try_from(int(sum)?).map_err(raised)?,
            top: byte(top)?,
            pieces: found,
        });
    }
    let surface = tagged::bytes(surface).map_err(raised)?;
    Ok(Scene { width: 1001, height: 1001, stacks, surface, water: vec![0; 1001 * 1001] })
}

fn survey_from(v: &Value) -> survey::Survey {
    let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let count = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
    let map = v.get("map").and_then(Value::as_array).cloned().unwrap_or_default();
    let side = |i: usize| map.get(i).and_then(Value::as_i64).unwrap_or(0);
    survey::Survey {
        name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
        file: v.get("file").and_then(Value::as_str).unwrap_or_default().to_owned(),
        map: (side(0), side(1)),
        built_tiles: count("builtTiles"),
        elements: count("elements"),
        moving_rides: count("movingRides"),
        largest_ride: count("largestRide"),
        rides: list("rides"),
        turned_down: list("turnedDown"),
    }
}

fn dispatch(assets: &Res<Assets>, call: &Call) -> Res<Answer> {
    let a = |name: &str| call.arg(name);
    let assets = || assets.as_ref().map_err(Clone::clone);
    match call.func.as_str() {
        "mksequence.trimmed_range" => {
            let mut values = Vec::new();
            for item in tagged::items(a("values")?).ok_or_else(|| raised("values is a list"))? {
                match tuple_of(item)?.as_slice() {
                    [value, weight] => values.push((*value, *weight)),
                    _ => return Err(raised("a value is a (value, weight) pair")),
                }
            }
            let (lo, hi) = bounds::trimmed_range(&values);
            answer(tagged::tuple(vec![json!(lo), json!(hi)]))
        }
        "mksequence.content_bounds" => {
            let scene = scene_from(a("counts")?, a("heights")?, a("surface")?)?;
            let map = spots::scene::Map::from_scene(scene).map_err(raised)?;
            let found = spots::bounds::content_bounds(&map).map_err(raised)?;
            answer(found.map_or(Value::Null, |b| bounds::bounds_value(&b)))
        }
        "mksequence.slug" => answer(json!(edits::slug(text(a("text")?)?, usize::try_from(int(a("limit")?)?).unwrap_or(0)))),
        "mksequence.park_key" => answer(json!(edits::park_key(&table(a("entry")?)?)?)),
        "mksequence.edits_path" => answer(json!(edits::edits_path(text(a("playlist_path")?)?))),
        "mksequence.load_edits" => answer(Value::Object(edits::load_edits(Path::new(text(a("path")?)?))?)),
        "mksequence.pinned" => answer(json!(edits::pinned(&plain(a("edit")?))?)),
        "mksequence.save_edits" => {
            edits::save_edits(Path::new(text(a("path")?)?), &table(a("edits")?)?)?;
            answer(Value::Null)
        }
        "mksequence.angle_weight" => {
            let opts = routes::Opts::from_json(&plain(a("opts")?)).map_err(raised)?;
            answer(tagged::float_value(opts.angle_weight(int(a("r")?)?).map_err(raised)?))
        }
        "mksequence.zoom_offset" => {
            let size = |v: &Value| -> Res<Option<[f64; 2]>> { if v.is_null() { Ok(None) } else { pair(v).map(|(w, h)| Some([w, h])) } };
            answer(json!(settings::zoom_offset(size(a("design")?)?, size(a("window")?)?)))
        }
        "mksequence.scale_views" => answer(views_value(&settings::scale_views(&views_from(a("views")?)?, int(a("offset")?)?))),
        "mksequence.resolve_park" => {
            let entry = table(a("entry")?)?;
            let defaults = table(a("defaults")?)?;
            let edits = opt_table(a("edits")?)?.unwrap_or_default();
            let profiles = opt_table(a("park_profiles")?)?.unwrap_or_default();
            let library = library_from(a("library")?)?;
            let layout = Layout::parse(text(a("layout")?)?).ok_or_else(|| raised("layout must be one of: plugin, stock"))?;
            let cx = pipeline::resolve::Context {
                assets: assets()?,
                base_dir: text(a("base_dir")?)?,
                defaults: &defaults,
                layout,
                edits: &edits,
                library: &library,
                park_profiles: &profiles,
                park_plugins: truth(a("park_plugins")?),
            };
            let mut out = Vec::new();
            let park = pipeline::resolve::resolve_park(&entry, usize::try_from(int(a("index")?)?).map_err(raised)?, &cx, &mut out)?;
            Ok(Answer { result: park_value(&park)?, args: None, stdout: String::from_utf8_lossy(&out).into_owned() })
        }
        "mksequence.write_script" => {
            let mut parks: Vec<Park> = list(a("parks")?)?.iter().map(park_from).collect::<Res<_>>()?;
            let layout = Layout::parse(text(a("layout")?)?).ok_or_else(|| raised("layout must be one of: plugin, stock"))?;
            let written = script::write_script(&mut parks, text(a("playlist_name")?)?, layout)?;
            let mut args = call.args.clone();
            if let Some(slot) = call.params.iter().position(|p| p == "parks") {
                if let Some(Value::Array(items)) = args.get_mut(slot) {
                    for (item, park) in items.iter_mut().zip(&parks) {
                        if let (Value::Object(m), Some(load)) = (item, park.load) {
                            m.insert("load".into(), json!(load));
                        }
                    }
                }
            }
            Ok(Answer { result: json!(written), args: Some(args), stdout: String::new() })
        }
        "mksequence.event_facts" => {
            let found = companion_pairs(a("found")?)?;
            let track: Track = tagged::items(a("track_all")?)
                .ok_or_else(|| raised("track_all is a set"))?
                .iter()
                .map(|t| match tuple_of(t)?.as_slice() {
                    [x, y, z] => Ok((*x, *y, *z)),
                    _ => Err(raised("a track key has three parts")),
                })
                .collect::<Res<_>>()?;
            let profile = plain(a("profile")?);
            let facts = settings::event_facts(
                &assets()?.definitions,
                &found,
                &plain(a("storage")?),
                text(a("saved_name")?)?,
                &track,
                Some(&profile).filter(|p| !p.is_null()),
                &table(a("own_entry")?)?,
                &table(a("opts")?)?,
            )?;
            answer(facts.unwrap_or(Value::Null))
        }
        "mksequence.park_settings" => {
            let own: HashSet<String> = tagged::items(a("own_views")?).map(|s| s.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
            let (w, h) = pair(a("map_wh")?)?;
            let flag = |v: &Value| if v.is_null() { None } else { Some(truth(v)) };
            let profile = plain(a("profile")?);
            let facts = plain(a("event_facts")?);
            let out = settings::park_settings(
                &table(a("opts")?)?,
                Some(&profile).filter(|p| !p.is_null()),
                &own,
                text(a("saved_name")?)?,
                (w as i64, h as i64),
                flag(a("scripts")?),
                flag(a("events")?),
                Some(&facts).filter(|f| !f.is_null()),
            )?;
            answer(out)
        }
        "mksequence.settings_changes" => answer(Value::Object(settings::settings_changes(&table(a("changes")?)?, &table(a("defaults")?)?)?)),
        "mksequence.event_change" => {
            let mut out = table(a("out")?)?;
            settings::event_change(&mut out, text(a("key")?)?, &plain(a("value")?))?;
            let mut args = call.args.clone();
            if let Some(slot) = call.params.iter().position(|p| p == "out") {
                args[slot] = Value::Object(out);
            }
            Ok(Answer { result: Value::Null, args: Some(args), stdout: String::new() })
        }
        "mksequence.park_settings_profiles" => {
            let props = opt_table(a("park_props")?)?;
            answer(Value::Object(settings::park_settings_profiles(props.as_ref(), &table(a("defaults")?)?, &table(a("park_profiles")?)?)?))
        }
        "mksequence.write_park_settings" => {
            let changed = settings::write_park_settings(Path::new(text(a("playlist_path")?)?), &plain(a("props")?))?;
            answer(json!(changed))
        }
        "mksequence.playlist_data" => {
            let parks: Vec<Park> = list(a("parks")?)?.iter().map(park_from).collect::<Res<_>>()?;
            let screen = plain(a("screen")?);
            let defaults = opt_table(a("defaults")?)?;
            let data = playlist::playlist_data(text(a("name")?)?, &parks, Some(&screen).filter(|s| !s.is_null()), defaults.as_ref(), opt_text(a("titles")?)?)?;
            answer(data)
        }
        "mksequence.prepare" => {
            let overrides = opt_table(a("overrides")?)?;
            let user_dir = opt_text(a("user_dir")?)?.map(Path::new);
            let p = build::prepare(
                text(a("playlist_path")?)?,
                truth(a("use_edits")?),
                overrides.as_ref(),
                truth(a("use_profiles")?),
                opt_text(a("layout")?)?,
                truth(a("use_live")?),
                user_dir,
            )?;
            let context = json!({
                "edits": p.edits,
                "shared": {"defaults": p.defaults, "layout": p.layout.name(), "parkPlugins": p.park_plugins, "profiles": p.use_profiles},
                "companions": null,
            });
            answer(json!({
                "playlist": p.playlist, "base_dir": p.base_dir, "name": p.name, "layout": p.layout.name(), "defaults": p.defaults,
                "entries": p.entries, "edits": p.edits, "park_profiles": p.park_profiles, "park_plugins": p.park_plugins,
                "context": context, "live": p.live,
            }))
        }
        "mksequence.companion_context" => {
            let entries: Vec<Table> = list(a("entries")?)?.iter().map(table).collect::<Res<_>>()?;
            let (library, digest) = build::companion_context(&entries, text(a("base_dir")?)?, &table(a("park_profiles")?)?)?;
            answer(tagged::tuple(vec![library_value(&library), json!(digest)]))
        }
        "mksequence.changed_parks" => {
            let user_dir = opt_text(a("user_dir")?)?.map(Path::new);
            let (changed, updated) = build::changed_parks(
                text(a("playlist_path")?)?,
                Path::new(text(a("cache_dir")?)?),
                truth(a("use_edits")?),
                truth(a("use_profiles")?),
                truth(a("use_live")?),
                user_dir,
            )?;
            if truth(a("detail")?) {
                answer(json!({"parks": changed, "updated": updated}))
            } else {
                answer(json!(changed.into_iter().chain(updated).collect::<Vec<_>>()))
            }
        }
        "mksequence.gallery_folders" => {
            let found = gallery::gallery_folders(Path::new(text(a("user_dir")?)?));
            answer(json!(found.iter().map(|p| parkdata::pytext::path_text(p)).collect::<Vec<_>>()))
        }
        "mksequence.gallery_copy" => {
            let folders: Vec<std::path::PathBuf> = list(a("folders")?)?.iter().filter_map(|f| f.as_str().map(std::path::PathBuf::from)).collect();
            answer(json!(gallery::gallery_copy(text(a("file")?)?, &folders)))
        }
        "mksequence.build" => {
            let overrides = opt_table(a("overrides")?)?;
            let mut request = Request::new(text(a("playlist_path")?)?, text(a("out_dir")?)?);
            request.seed = if a("seed")?.is_null() { None } else { Some(int(a("seed")?)?) };
            request.layout = opt_text(a("layout")?)?;
            request.use_edits = truth(a("use_edits")?);
            request.overrides = overrides.as_ref();
            request.use_profiles = truth(a("use_profiles")?);
            request.cache_dir = opt_text(a("cache_dir")?)?;
            request.use_live = truth(a("use_live")?);
            request.user_dir = opt_text(a("user_dir")?)?.map(Path::new);
            request.skip_missing = truth(a("skip_missing")?);
            let mut out = Vec::new();
            let built = build::build(assets()?, &request, None, &mut out)?;
            let parks = built.parks.iter().map(park_value).collect::<Res<Vec<_>>>()?;
            let companions: Vec<Value> = built.companions.iter().map(|w| json!([w.file, w.meta.to_value(), w.parks])).collect();
            let result = json!({
                "name": built.name, "layout": built.layout.name(), "dir": built.dir, "parks": parks, "playlist": built.playlist,
                "titleMusic": built.title_music, "companionDir": built.companion_dir, "companions": companions,
                "source": built.source, "live": built.live,
            });
            Ok(Answer { result, args: None, stdout: String::from_utf8_lossy(&out).into_owned() })
        }
        "mksequence.load_built" => answer(build::load_built(text(a("result_path")?)?)?),
        "mksequence.apply_live_edits" => {
            let keys: HashSet<String> = tagged::items(a("keys")?).map(|s| s.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
            answer(Value::Object(edits::apply_live_edits(&table(a("edits")?)?, opt_table(a("live_edits")?)?.as_ref(), &keys)?))
        }
        "mksequence.playlist_name" => {
            let playlist = opt_table(a("playlist")?)?;
            answer(json!(props::playlist_name(text(a("playlist_path")?)?, playlist.as_ref())?))
        }
        "mksequence.generation_values" => answer(props::generation_values(&table(a("defaults")?)?, &table(a("playlist")?)?)?),
        "mksequence.apply_generation" => {
            let mut data = table(a("data")?)?;
            props::apply_generation(&mut data, &table(a("generation")?)?)?;
            let mut args = call.args.clone();
            if let Some(slot) = call.params.iter().position(|p| p == "data") {
                args[slot] = Value::Object(data);
            }
            Ok(Answer { result: Value::Null, args: Some(args), stdout: String::new() })
        }
        "mksequence.apply_props" => answer(Value::Object(props::apply_props(&table(a("playlist")?)?, &table(a("props")?)?)?)),
        "mksequence.reorder_parks" => answer(json!(props::reorder_parks(text(a("text")?)?, &list(a("parks")?)?))),
        "ridesurvey.survey" => {
            let found = survey::survey(assets()?, text(a("path")?)?, opt_text(a("member")?)?, &table(a("opts")?)?, truth(a("fill")?))?;
            answer(found.to_value())
        }
        "ridesurvey.line" => answer(json!(survey::line(&survey_from(&plain(a("p")?))))),
        "ridesurvey.parks_of" => {
            let args: Vec<String> = list(a("args")?)?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
            let found = survey::parks_of(&args)?;
            answer(Value::Array(found.into_iter().map(|(p, m)| tagged::tuple(vec![json!(p), json!(m)])).collect()))
        }
        "viewstability.same" => {
            let (x, y) = (View::from_json(&plain(a("a")?)).map_err(raised)?, View::from_json(&plain(a("b")?)).map_err(raised)?);
            answer(json!(pipeline::stability::same(&x, &y)))
        }
        "viewstability.close_ups" => {
            let park = plain(a("park")?);
            let views = park.get("views").and_then(Value::as_array).cloned().unwrap_or_default();
            answer(Value::Array(views.into_iter().filter(|v| !v.get("overview").is_some_and(truth)).collect()))
        }
        _ => Err(Failure::Unsupported),
    }
}

fn main() -> std::io::Result<()> {
    let assets = Assets::load().map_err(|e| e.to_string());
    let assets = assets.map_err(raised);
    rctcall::serve("pipeline", |call| dispatch(&assets, call))
}
