//! Tagged arguments in, tagged answers out: each Python function the check calls, mapped onto the library.

use std::collections::{HashMap, HashSet};

use parkdata::companions::{Companion, Track};
use rctcall::serde_json::{json, Map, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use routes::circuit::{circuit_order, route_cost, route_legs, route_metrics, route_stops};
use routes::events::{companion_views, cue_text, place_cuts, place_shows, spot_zoom, CompanionScene};
use routes::geometry::{box_hull, convex_hull, outside_share, pan_length, screen_point, ContentBox, Eye};
use routes::pans::{pan_pairs, pan_speeds, pan_timing, park_duration, plan_pan, stretch_pans};
use routes::parkscene::{Ordered, RideInfo, RideScene, RideTable};
use routes::placement::{bead_views, nudge_pans, path_fill, Candidate, Levels};
use routes::rides::ride_pans;
use routes::track::{track_parts, Tiles};
use routes::{Opts, View};
use spots::fill::Rasters;

use crate::parks::{Loaded, Parks};

type Res<T> = Result<T, Failure>;

fn fail<T>(what: impl Into<String>) -> Res<T> {
    Err(Failure::Raised(what.into()))
}

fn raised(e: impl std::fmt::Display) -> Failure {
    Failure::Raised(e.to_string())
}

fn num(v: &Value) -> Res<f64> {
    tagged::float(v).ok_or_else(|| raised(format!("not a number: {v}")))
}

fn int(v: &Value) -> Res<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).ok_or_else(|| raised("not an integer")),
        Value::Bool(b) => Ok(i64::from(*b)),
        _ => fail(format!("not an integer: {v}")),
    }
}

fn list(v: &Value) -> Res<&Vec<Value>> {
    tagged::items(v).ok_or_else(|| raised("not a list"))
}

fn text(v: &Value) -> Res<&str> {
    v.as_str().ok_or_else(|| raised("not a string"))
}

fn flag(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn reference<'a>(v: &'a Value) -> Option<&'a str> {
    v.as_object().filter(|m| m.len() == 1).and_then(|m| m.get("__ref__")).and_then(Value::as_str)
}

fn views_of(v: &Value) -> Res<Vec<View>> {
    list(v)?.iter().map(|x| View::from_json(x).map_err(raised)).collect()
}

fn view_of(v: &Value) -> Res<View> {
    View::from_json(v).map_err(raised)
}

fn views_value(views: &[View]) -> Value {
    Value::Array(views.iter().map(View::to_json).collect())
}

fn opts_of(v: &Value) -> Res<Opts> {
    Opts::from_json(v).map_err(raised)
}

fn eye_of(v: &Value) -> Res<Eye> {
    let get = |k: &str| v.get(k).ok_or_else(|| raised(format!("missing {k}")));
    Ok(Eye { x: num(get("x")?)?, y: num(get("y")?)?, z: num(get("z")?)?, rotation: int(get("rotation")?)? })
}

fn pair_of(v: &Value) -> Res<(f64, f64)> {
    match list(v)?.as_slice() {
        [x, y] => Ok((num(x)?, num(y)?)),
        _ => fail("a point is (x, y)"),
    }
}

fn screen_of(v: &Value) -> Res<[f64; 2]> {
    let (w, h) = pair_of(v)?;
    Ok([w, h])
}

fn point_value(p: (f64, f64)) -> Value {
    tagged::tuple(vec![tagged::float_value(p.0), tagged::float_value(p.1)])
}

fn content_box(v: &Value) -> Res<Option<ContentBox>> {
    let Some(m) = v.as_object().filter(|m| !m.is_empty()) else {
        return Ok(None);
    };
    let get = |k: &str| m.get(k).ok_or_else(|| raised(format!("missing {k}"))).and_then(int);
    Ok(Some(ContentBox { x0: get("x0")?, y0: get("y0")?, x1: get("x1")?, y1: get("y1")?, z0: get("z0")?, z1: get("z1")? }))
}

fn triple(v: &Value) -> Res<(i64, i64, i64)> {
    match list(v)?.as_slice() {
        [x, y, z] => Ok((int(x)?, int(y)?, int(z)?)),
        _ => fail("a key is (x, y, z)"),
    }
}

fn pairs_of(v: &Value) -> Res<Vec<(Value, &Value)>> {
    tagged::pairs(v).ok_or_else(|| raised("not a dict"))
}

fn tiles_of(v: &Value) -> Res<Tiles> {
    let mut tiles = Tiles::new();
    for (key, z) in pairs_of(v)? {
        let (x, y) = pair_of(&key)?;
        tiles.set((x as i64, y as i64), int(z)?);
    }
    Ok(tiles)
}

fn tiles_value(tiles: &Tiles) -> Value {
    tagged::dict(tiles.iter().map(|((x, y), z)| (tagged::tuple(vec![json!(x), json!(y)]), json!(z))).collect())
}

fn ride_dict(v: &Value, loaded: Option<&Loaded>) -> Res<Ordered<i64>> {
    if reference(v).is_some() {
        return Ok(loaded.ok_or_else(|| raised("no park for the reference"))?.track.rides.clone());
    }
    let mut out = Ordered::default();
    for (key, ride) in pairs_of(v)? {
        out.insert(triple(&key)?, int(ride)?);
    }
    Ok(out)
}

fn piece_dict(v: &Value, loaded: Option<&Loaded>) -> Res<Ordered<(i64, i64)>> {
    if reference(v).is_some() {
        return Ok(loaded.ok_or_else(|| raised("no park for the reference"))?.track.pieces.clone());
    }
    let mut out = Ordered::default();
    for (key, piece) in pairs_of(v)? {
        match list(piece)?.as_slice() {
            [ride, direction] => out.insert(triple(&key)?, (int(ride)?, int(direction)?)),
            _ => return fail("a piece is (ride, direction)"),
        }
    }
    Ok(out)
}

fn vehicle_list(v: &Value, loaded: Option<&Loaded>) -> Res<Vec<[i64; 6]>> {
    if reference(v).is_some() {
        return Ok(loaded.ok_or_else(|| raised("no park for the reference"))?.vehicles.clone());
    }
    list(v)?
        .iter()
        .map(|row| match list(row)?.as_slice() {
            [a, b, c, d, e, f] => Ok([int(a)?, int(b)?, int(c)?, int(d)?, int(e)?, int(f)?]),
            _ => fail("a vehicle has six numbers"),
        })
        .collect()
}

fn ride_table(v: &Value, loaded: Option<&Loaded>) -> Res<RideTable> {
    if reference(v).is_some() {
        return Ok(loaded.ok_or_else(|| raised("no park for the reference"))?.info.clone());
    }
    if v.is_null() {
        return Ok(RideTable::new());
    }
    let mut out = RideTable::new();
    for (key, ride) in pairs_of(v)? {
        let key = match &key {
            Value::String(s) => s.parse().map_err(raised)?,
            other => int(other)?,
        };
        let status = int(ride.get("status").ok_or_else(|| raised("a ride has a status"))?)?;
        let name = ride.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        out.insert(key, RideInfo { status, name });
    }
    Ok(out)
}

/// The rasters a pool names: its `rasters` member, a reference rebuilt from the request's pool options.
fn rasters_of(pool: Option<&Value>, loaded: Option<&Loaded>, refs: &Value) -> Res<Option<std::rc::Rc<Rasters>>> {
    let Some(named) = pool.and_then(|p| p.get("rasters")).filter(|r| reference(r).is_some()) else {
        return Ok(None);
    };
    let _ = named;
    let loaded = loaded.ok_or_else(|| raised("no park for the rasters"))?;
    let opts = refs.get("pool_opts").ok_or_else(|| raised("the request has no pool options"))?;
    loaded.rasters(opts).map(Some)
}

fn candidate(v: &Value) -> Res<Candidate> {
    let row = list(v)?;
    if row.len() < 11 {
        return fail("a candidate has eleven members");
    }
    Ok(Candidate {
        score: num(&row[0])?,
        x: num(&row[1])?,
        y: num(&row[2])?,
        z: num(&row[3])?,
        rotation: if row[5].is_null() { None } else { Some(int(&row[5])?) },
        spot_score: num(&row[6])?,
        seen: num(&row[7])?,
        fill: num(&row[10])?,
    })
}

fn levels_of(pool: &Value) -> Res<Levels> {
    let levels = pool.get("levels").ok_or_else(|| raised("the pool has no levels"))?;
    let mut out = Levels::new();
    for (level, candidates) in pairs_of(levels)? {
        out.insert(int(&level)?, list(candidates)?.iter().map(candidate).collect::<Res<Vec<_>>>()?);
    }
    Ok(out)
}

fn answer(result: Value) -> Res<Answer> {
    Ok(Answer::of(result))
}

/// An answer for a stage that changes its views in place: the arguments after the call, with `views` replaced.
fn answer_views(call: &Call, result: Value, views: &[View]) -> Res<Answer> {
    let at = call.params.iter().position(|p| p == "views").ok_or_else(|| raised("no views argument"))?;
    let mut args = call.args.clone();
    args[at] = views_value(views);
    Ok(Answer { result, args: Some(args), stdout: String::new() })
}

fn point_list(v: &Value) -> Res<Vec<(f64, f64)>> {
    list(v)?.iter().map(pair_of).collect()
}

fn points_value(points: &[(f64, f64)]) -> Value {
    Value::Array(points.iter().map(|&p| point_value(p)).collect())
}

fn companion_list(v: &Value) -> Res<Vec<Companion>> {
    list(v)?
        .iter()
        .map(|c| match list(c)?.as_slice() {
            [label, code] => Ok(Companion { label: text(label)?.to_owned(), code: text(code)?.to_owned() }),
            _ => fail("a companion is (label, code)"),
        })
        .collect()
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

pub fn dispatch(parks: &mut Parks, call: &Call, refs: &Value) -> Res<Answer> {
    let a = |name: &str| call.arg(name);
    let needs_park = || -> Res<std::rc::Rc<Loaded>> { fail("this call needs park data") };
    let _ = needs_park;
    match call.func.as_str() {
        "mksequence.screen_point" => {
            let p = screen_point(num(a("x")?)?, num(a("y")?)?, num(a("z")?)?, int(a("rotation")?)?);
            answer(point_value(p))
        }
        "mksequence.convex_hull" => answer(points_value(&convex_hull(&point_list(a("points")?)?))),
        "mksequence.box_hull" => {
            let area = content_box(a("box")?)?.ok_or_else(|| raised("an empty box"))?;
            answer(points_value(&box_hull(&area, int(a("rotation")?)?)))
        }
        "mksequence.outside_share" => {
            let share = outside_share(
                &point_list(a("hull")?)?,
                &eye_of(a("view")?)?,
                int(a("zoom")?)?,
                screen_of(a("screen")?)?,
                int(a("nx")?)?,
                int(a("ny")?)?,
            )
            .map_err(raised)?;
            answer(tagged::float_value(share))
        }
        "mksequence.pan_length" => answer(tagged::float_value(pan_length(&eye_of(a("a")?)?, &eye_of(a("b")?)?))),
        "mksequence.pan_tolerance" => {
            let opts = opts_of(a("opts")?)?;
            answer(tagged::float_value(opts.tolerance(int(a("zoom")?)?)))
        }
        "mksequence.spot_zoom" => {
            let tiles: Vec<(i64, i64)> = list(a("tiles")?)?
                .iter()
                .map(|t| pair_of(t).map(|(x, y)| (x as i64, y as i64)))
                .collect::<Res<_>>()?;
            answer(json!(spot_zoom(&tiles).map_err(raised)?))
        }
        "mksequence.track_parts" => {
            let parts = track_parts(&tiles_of(a("tiles")?)?);
            answer(Value::Array(parts.iter().map(tiles_value).collect()))
        }
        "mksequence.is_cut" => answer(json!(view_of(a("view")?)?.is_cut())),
        "mksequence.in_route" => answer(json!(view_of(a("v")?)?.in_route())),
        "mksequence.cue_text" => {
            let cue = a("cue")?.as_object().ok_or_else(|| raised("a cue is a table"))?;
            answer(json!(cue_text(cue).map_err(raised)?))
        }
        "mksequence.route_cost" => {
            let cost = route_cost(&view_of(a("a")?)?, &view_of(a("b")?)?, &opts_of(a("opts")?)?).map_err(raised)?;
            answer(tagged::float_value(cost))
        }
        "mksequence.route_legs" => {
            let legs = route_legs(&views_of(a("close")?)?);
            answer(Value::Array(legs.into_iter().map(|leg| tagged::tuple(leg.into_iter().map(|i| json!(i)).collect())).collect()))
        }
        "mksequence.plan_pan" => {
            let planned = plan_pan(
                &view_of(a("a")?)?,
                &view_of(a("b")?)?,
                num(a("move_ms")?)?,
                &opts_of(a("opts")?)?,
                flag(a("returning")?),
            )
            .map_err(raised)?;
            answer(planned.map_or(Value::Null, |p| {
                tagged::tuple(vec![json!(p.zoom), tagged::float_value(p.speed), tagged::float_value(p.tolerance)])
            }))
        }
        "mksequence.pan_pairs" => {
            let views = views_of(a("views")?)?;
            let pairs = pan_pairs(&views)
                .into_iter()
                .map(|p| tagged::tuple(vec![views[p.from].to_json(), views[p.to].to_json(), json!(p.returning)]))
                .collect();
            answer(Value::Array(pairs))
        }
        "mksequence.pan_speeds" => {
            let speeds = pan_speeds(&views_of(a("views")?)?, &opts_of(a("opts")?)?).map_err(raised)?;
            answer(rctcall::serde_json::to_value(speeds).map_err(raised)?)
        }
        "mksequence.stretch_pans" => {
            let mut views = views_of(a("views")?)?;
            let (count, added) = stretch_pans(&mut views, &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, tagged::tuple(vec![json!(count), tagged::float_value(added)]), &views)
        }
        "mksequence.park_duration" => {
            let mut views = views_of(a("views")?)?;
            park_duration(&mut views, &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, views_value(&views), &views)
        }
        "mksequence.pan_timing" => {
            let mut views = views_of(a("views")?)?;
            let out = pan_timing(&mut views, &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, views_value(&out), &views)
        }
        "mksequence.route_metrics" => match route_metrics(&views_of(a("views")?)?).map_err(raised)? {
            None => answer(Value::Null),
            Some(m) => answer(rctcall::serde_json::to_value(m).map_err(raised)?),
        },
        "mksequence.route_stops" => {
            let mut views = views_of(a("views")?)?;
            let out = route_stops(&mut views, &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, views_value(&out), &views)
        }
        "mksequence.circuit_order" => {
            let mut views = views_of(a("views")?)?;
            let out = circuit_order(&mut views, &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, views_value(&out), &views)
        }
        "mksequence.place_cuts" => answer(views_value(&place_cuts(&views_of(a("views")?)?).map_err(raised)?)),
        "mksequence.place_shows" => answer(views_value(&place_shows(&views_of(a("views")?)?))),
        "mksequence.path_fill" => {
            let loaded = parks.get(refs)?;
            let rasters = loaded.rasters(refs.get("pool_opts").ok_or_else(|| raised("no pool options"))?)?;
            let fill = path_fill(
                &rasters,
                &eye_of(a("a")?)?,
                &eye_of(a("b")?)?,
                int(a("zoom")?)?,
                screen_of(a("screen")?)?,
                num(a("land")?)?,
                int(a("samples")?)?,
            )
            .map_err(raised)?;
            answer(tagged::float_value(fill))
        }
        "mksequence.nudge_pans" => {
            let mut views = views_of(a("views")?)?;
            let pool = a("pool")?;
            let loaded = if pool.is_null() { None } else { Some(parks.get(refs)?) };
            let rasters = rasters_of(Some(pool), loaded.as_deref(), refs)?;
            nudge_pans(&mut views, rasters.as_deref(), &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, views_value(&views), &views)
        }
        "mksequence.bead_views" => {
            let mut views = views_of(a("views")?)?;
            let pool = a("pool")?;
            let levels = if pool.is_null() { None } else { Some(levels_of(pool)?) };
            let out = bead_views(&mut views, levels.as_ref(), &opts_of(a("opts")?)?).map_err(raised)?;
            answer_views(call, views_value(&out), &views)
        }
        "mksequence.ride_pans" => {
            let mut views = views_of(a("views")?)?;
            let opts = opts_of(a("opts")?)?;
            let loaded = parks.get(refs)?;
            let pool = views.first().and_then(|v| v.extra.get("_pool"));
            let rasters = rasters_of(pool, Some(&loaded), refs)?;
            let rides = ride_dict(a("rides")?, Some(&loaded))?;
            let pieces = piece_dict(a("pieces")?, Some(&loaded))?;
            let vehicles = vehicle_list(a("vehicles")?, Some(&loaded))?;
            let info = ride_table(a("info")?, Some(&loaded))?;
            let scene = RideScene {
                map: &loaded.map,
                rides: &rides,
                pieces: &pieces,
                vehicles: &vehicles,
                info: &info,
                water: !a("water")?.is_null(),
            };
            let area = content_box(a("box")?)?;
            let out = ride_pans(&mut views, &scene, area.as_ref(), &opts, rasters.as_deref()).map_err(raised)?;
            answer_views(call, views_value(&out), &views)
        }
        "mksequence.companion_views" => companions(parks, call, refs),
        _ => Err(Failure::Unsupported),
    }
}

fn companions(parks: &mut Parks, call: &Call, refs: &Value) -> Res<Answer> {
    let a = |name: &str| call.arg(name);
    let loaded = parks.get(refs)?;
    let defs = parks.definitions()?;
    let entry = plain(a("entry")?);
    let entry = entry.as_object().cloned().ok_or_else(|| raised("an entry is a table"))?;
    let found = companion_list(a("found")?)?;
    let storage = plain(a("storage")?);
    let track: Vec<((i64, i64, i64), i64)> = match a("track")? {
        v if reference(v).is_some() => loaded.track.rides.iter().cloned().collect(),
        v => pairs_of(v)?.into_iter().map(|(k, r)| Ok((triple(&k)?, int(r)?))).collect::<Res<_>>()?,
    };
    let track_all: Track = list(a("track_all")?)?.iter().map(triple).collect::<Res<HashSet<_>>>()?;
    let mut report: Option<Vec<Value>> = match a("report")? {
        Value::Null => None,
        v => Some(list(v)?.clone()),
    };
    let scene = CompanionScene {
        entry: &entry,
        found: &found,
        storage: &storage,
        park_name: text(a("park_name")?)?,
        map: &loaded.map,
        saved_rotation: int(a("saved_rotation")?)?,
        hold: num(a("hold")?)?,
        track: &track,
        track_all: Some(&track_all),
        show_pan: num(a("show_pan")?)?,
        cue_pan: num(a("cue_pan")?)?,
    };
    let views = companion_views(&scene, &defs, report.as_mut()).map_err(raised)?;
    let mut args = call.args.clone();
    if let (Some(report), Some(at)) = (report, call.params.iter().position(|p| p == "report")) {
        args[at] = Value::Array(report);
    }
    Ok(Answer { result: views_value(&views), args: Some(args), stdout: String::new() })
}

#[allow(dead_code)]
fn unused(_: &HashMap<String, Map<String, Value>>) {}
