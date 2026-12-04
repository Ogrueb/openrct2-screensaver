//! The check's call driver for the view generator's later stages and `districts.py`.
#![forbid(unsafe_code)]

#[path = "viewgen-driver/convert.rs"]
mod convert;
#[path = "viewgen-driver/session.rs"]
mod session;

use std::collections::HashSet;
use std::io::{self, BufRead, Write};

use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use serde_json::{json, Value};
use spots::pool::Pool;
use viewgen::district_views::district_views;
use viewgen::generate::spot_views;
use viewgen::grid::grid_views;
use viewgen::holds::spot_holds;
use viewgen::options::{DistrictOptions, HoldOptions, ViewOptions};
use viewgen::points::{built_tops, distance, snap, spot_points, tower_points, Point};
use viewgen::screen;
use viewgen::tower_views::tower_views;
use viewgen::watershed::{basins, districts_of, gaussian_blur, merge_basins, Sizes};

use convert::{bad, bounds_from, dict, float, int, list, pair, plain, pool_from, pool_to, views_from, views_to, Fallible};
use session::Session;

const ENV_KEYS: [&str; 3] = ["HOME", "XDG_CONFIG_HOME", "RCT_SCREENSAVER_HOME"];

fn view_options(call: &Call) -> Fallible<ViewOptions> {
    Ok(ViewOptions::from_json(&plain(call.arg("opts")?))?)
}

fn district_options(call: &Call) -> Fallible<DistrictOptions> {
    Ok(DistrictOptions::from_json(&plain(call.arg("opts")?))?)
}

/// The park's pool for a call: the argument, or `None` when it is null.
fn pool_arg(call: &Call, entry: &session::Entry) -> Fallible<Option<Pool>> {
    match call.arg("pool")? {
        Value::Null => Ok(None),
        v => Ok(Some(pool_from(v, &entry.map)?)),
    }
}

fn points_value(points: &[Point]) -> Fallible<Value> {
    serde_json::to_value(points).map_err(|e| Failure::Raised(e.to_string()))
}

fn points_from(v: &Value) -> Fallible<Vec<Point>> {
    serde_json::from_value(plain(v)).map_err(|e| Failure::Raised(format!("points: {e}")))
}

fn tile_value(t: (i64, i64)) -> Value {
    tagged::tuple(vec![json!(t.0), json!(t.1)])
}

fn answer_with_args(result: Value, call: &Call, changed: &[(&str, Value)]) -> Answer {
    let args = call
        .params
        .iter()
        .zip(&call.args)
        .map(|(name, value)| changed.iter().find(|(n, _)| n == name).map_or_else(|| value.clone(), |(_, v)| v.clone()))
        .collect();
    Answer { result, args: Some(args), stdout: String::new() }
}

fn holds_of(call: &Call) -> Fallible<Answer> {
    let opts = HoldOptions::from_json(&plain(call.arg("opts")?))?;
    let mut views = call.arg("views")?.as_array().cloned().ok_or_else(|| bad("views"))?;
    let scores = list(call.arg("scores")?)?.iter().map(float).collect::<Fallible<Vec<_>>>()?;
    let mut holds: Vec<Option<f64>> = views.iter().map(|v| v.get("hold").and_then(Value::as_f64)).collect();
    let total = spot_holds(&mut holds, &scores, &opts);
    // the Python sets the holds it reached before it fails
    for (view, hold) in views.iter_mut().zip(&holds) {
        if let (Some(h), Some(m)) = (hold, view.as_object_mut()) {
            m.insert("hold".into(), json!(h));
        }
    }
    let total = total?;
    Ok(answer_with_args(json!(total), call, &[("views", Value::Array(views))]))
}

fn handle(session: &mut Session, call: &Call, refs: &Value) -> Result<Answer, Failure> {
    match call.func.as_str() {
        "mksequence.screen_extent" => {
            let b = bounds_from(call.arg("bounds")?)?;
            let ((x0, x1), (y0, y1)) = screen::screen_extent(&b, int(call.arg("rotation")?)?);
            Ok(Answer::of(json!([[x0, x1], [y0, y1]])))
        }
        "mksequence.fit_zoom" => {
            let extent = list(call.arg("extent")?)?;
            let (xs, ys) = match extent.as_slice() {
                [x, y] => (pair(x)?, pair(y)?),
                _ => return Err(bad("extent")),
            };
            let screen_size = pair(call.arg("screen")?)?;
            Ok(Answer::of(json!(screen::fit_zoom((xs, ys), [screen_size.0, screen_size.1]))))
        }
        "mksequence.overview_zoom" => {
            let b = bounds_from(call.arg("bounds")?)?;
            let s = pair(call.arg("screen")?)?;
            Ok(Answer::of(json!(screen::overview_zoom(&b, int(call.arg("rotation")?)?, [s.0, s.1]))))
        }
        "mksequence.spot_holds" => holds_of(call),
        "mksequence.grid_views" => {
            let entry = session.park(refs)?;
            let opts = plain(call.arg("opts")?);
            let get = |k: &str| opts.get(k).ok_or_else(|| bad("option missing"));
            let views = grid_views(&entry.map, int(get("cell")?)?, int(get("count")?)?, float(get("min_score")?)?);
            Ok(Answer::of(serde_json::to_value(views).map_err(|e| Failure::Raised(e.to_string()))?))
        }
        "mksequence.spot_views" => {
            let opts = view_options(call)?;
            let entry = session.park(refs)?;
            let pool = pool_arg(call, entry)?;
            match spot_views(&entry.map, &opts, pool)? {
                None => Ok(Answer::of(json!([]))),
                Some(made) => {
                    let mut views = views_to(&made.views)?;
                    let pool_json = pool_to(&made.pool, &entry.map, &opts);
                    if let Some(first) = views.get_mut(0).and_then(Value::as_object_mut) {
                        first.insert("_pool".into(), pool_json);
                    }
                    Ok(Answer::of(views))
                }
            }
        }
        "mksequence.district_views" => {
            let opts = view_options(call)?;
            let entry = session.park(refs)?;
            let pool = pool_arg(call, entry)?.ok_or_else(|| bad("no pool"))?;
            let mut views = views_from(call.arg("views")?)?;
            let summary = district_views(&mut views, &pool, &entry.map, &opts)?;
            let result = match summary {
                Some(s) => serde_json::to_value(s).map_err(|e| Failure::Raised(e.to_string()))?,
                None => Value::Null,
            };
            Ok(answer_with_args(result, call, &[("views", views_to(&views)?)]))
        }
        "mksequence.tower_views" => {
            let opts = view_options(call)?;
            let pool_opts = refs.get("pool_opts");
            let has_rasters = call.arg("pool")?.get("rasters").is_some_and(|r| !r.is_null());
            let entry = session.park(refs)?;
            if has_rasters {
                entry.paint(pool_opts.ok_or_else(|| bad("the case names no pool options"))?)?;
            }
            let mut views = views_from(call.arg("views")?)?;
            let mut scores = list(call.arg("scores")?)?.iter().map(float).collect::<Fallible<Vec<_>>>()?;
            let rasters = if has_rasters { pool_opts.and_then(|o| entry.rasters(o)) } else { None };
            let done = tower_views(&mut views, &mut scores, &entry.map, rasters, &opts);
            let result = match done? {
                None => Value::Null,
                Some(b) => json!(b),
            };
            Ok(answer_with_args(result, call, &[("views", views_to(&views)?), ("scores", json!(scores))]))
        }
        "districts.distance" => {
            let (a, b): (Point, Point) = (point_of(call.arg("a")?)?, point_of(call.arg("b")?)?);
            Ok(Answer::of(json!(distance(&a, &b))))
        }
        "districts.snap" => {
            let built: HashSet<(i64, i64)> = list(call.arg("built")?)?.iter().map(pair).collect::<Fallible<_>>()?;
            let (x, y) = snap(int(call.arg("x")?)?, int(call.arg("y")?)?, &built, int(call.arg("limit")?)?);
            Ok(Answer::of(tile_value((x, y))))
        }
        "districts.spot_points" => {
            let opts = view_options(call)?;
            let entry = session.park(refs)?;
            let pool = pool_arg(call, entry)?.ok_or_else(|| bad("no pool"))?;
            Ok(Answer::of(points_value(&spot_points(&pool, &entry.map, &opts)?)?))
        }
        "districts.tower_points" => {
            let opts = district_options(call)?;
            let entry = session.park(refs)?;
            Ok(Answer::of(points_value(&tower_points(&entry.map, &opts)?)?))
        }
        "districts.built_tops" => {
            let entry = session.park(refs)?;
            let tops = built_tops(&entry.map, int(call.arg("gap")?)?, int(call.arg("reach")?)?);
            Ok(Answer::of(dict(tops.into_iter().map(|(t, top)| (tile_value(t), json!(top))).collect())))
        }
        "districts.gaussian_blur" => {
            let grid = list(call.arg("grid")?)?.iter().map(float).collect::<Fallible<Vec<_>>>()?;
            let (w, h) = (usize::try_from(int(call.arg("w")?)?).map_err(|_| bad("w"))?, usize::try_from(int(call.arg("h")?)?).map_err(|_| bad("h"))?);
            Ok(Answer::of(json!(gaussian_blur(&grid, w, h, float(call.arg("sigma")?)?)?)))
        }
        "districts.basins" => {
            let opts = district_options(call)?;
            let bounds = bounds_from(call.arg("bounds")?)?;
            let entry = session.park(refs)?;
            let found = basins(&entry.map, &bounds, &opts)?;
            let labels = found.labels.iter().map(|&(t, b)| (tile_value(t), json!(b))).collect();
            let peaks = found.peaks.iter().map(|&(b, d)| (json!(b), json!(d))).collect();
            let saddles = found.saddles.iter().map(|&((a, b), d)| (tagged::tuple(vec![json!(a), json!(b)]), json!(d))).collect();
            Ok(Answer::of(tagged::tuple(vec![dict(labels), dict(peaks), dict(saddles)])))
        }
        "districts.merge_basins" => {
            let opts = district_options(call)?;
            let peaks = tagged::pairs(call.arg("peaks")?)
                .ok_or_else(|| bad("peaks"))?
                .into_iter()
                .map(|(k, v)| Ok((usize::try_from(int(&k)?).map_err(|_| bad("basin"))?, float(v)?)))
                .collect::<Fallible<Vec<_>>>()?;
            let saddles = tagged::pairs(call.arg("saddles")?)
                .ok_or_else(|| bad("saddles"))?
                .into_iter()
                .map(|(k, v)| {
                    let (a, b) = pair(&k)?;
                    Ok(((usize::try_from(a).map_err(|_| bad("basin"))?, usize::try_from(b).map_err(|_| bad("basin"))?), float(v)?))
                })
                .collect::<Fallible<Vec<_>>>()?;
            let mut sizes = Sizes::default();
            for (k, v) in tagged::pairs(call.arg("sizes")?).ok_or_else(|| bad("sizes"))? {
                match k {
                    Value::Null => sizes.total = int(v)?,
                    k => {
                        sizes.per_basin.insert(int(&k)?, int(v)?);
                    }
                }
            }
            let merged = merge_basins(&peaks, &saddles, &sizes, &opts)?;
            Ok(Answer::of(dict(merged.into_iter().map(|(b, r)| (json!(b), json!(r))).collect())))
        }
        "districts.districts_of" => {
            let opts = district_options(call)?;
            let bounds = bounds_from(call.arg("bounds")?)?;
            let points = points_from(call.arg("points")?)?;
            let entry = session.park(refs)?;
            let found = districts_of(&points, &entry.map, &bounds, &opts)?;
            let groups: Vec<Value> = found.groups.iter().map(|g| json!(g)).collect();
            let tiles = found.tiles.iter().map(|&(t, k)| (tile_value(t), json!(k))).collect();
            Ok(Answer::of(tagged::tuple(vec![Value::Array(groups), dict(tiles), json!({"basins": found.basins})])))
        }
        _ => Err(Failure::Unsupported),
    }
}

fn point_of(v: &Value) -> Fallible<Point> {
    // `distance` reads only the position: x, y and z
    let at = |k: &str| v.get(k).ok_or_else(|| bad("point member missing"));
    Ok(Point {
        x: int(at("x")?)?,
        y: int(at("y")?)?,
        z: int(at("z")?)?,
        zoom: 0,
        rotation: None,
        kind: viewgen::points::Kind::Spot,
        cell: 0,
        score: 0.0,
        active: 0.0,
        moved: None,
        height: None,
        tiles: None,
        elements: None,
        name: None,
    })
}

fn respond(session: &mut Session, request: &Value) -> Value {
    match request.get("op").and_then(Value::as_str) {
        Some("hello") => json!({"ok": true, "protocol": 1, "name": "viewgen"}),
        Some("call") => {
            let env = request.get("env").and_then(Value::as_object).cloned().unwrap_or_default();
            for key in ENV_KEYS {
                match env.get(key).and_then(Value::as_str) {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            let strings = |name: &str| -> Vec<String> {
                request.get(name).and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default()
            };
            let call = Call {
                func: request.get("fn").and_then(Value::as_str).unwrap_or_default().to_string(),
                params: strings("params"),
                args: request.get("args").and_then(Value::as_array).cloned().unwrap_or_default(),
            };
            let refs = request.get("refs").cloned().unwrap_or(Value::Null);
            match handle(session, &call, &refs) {
                Ok(a) => {
                    let mut m = serde_json::Map::new();
                    m.insert("ok".into(), json!(true));
                    m.insert("found".into(), json!(true));
                    m.insert("result".into(), a.result);
                    if let Some(args) = a.args {
                        m.insert("args".into(), Value::Array(args));
                    }
                    Value::Object(m)
                }
                Err(Failure::Unsupported) => json!({"ok": false, "found": true, "error": "unsupported"}),
                Err(Failure::Raised(e)) => json!({"ok": false, "found": true, "error": e}),
            }
        }
        _ => json!({"ok": false, "found": true, "error": "unsupported"}),
    }
}

fn main() -> io::Result<()> {
    let mut session = Session::default();
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => respond(&mut session, &request),
            Err(e) => json!({"ok": false, "found": true, "error": format!("bad request: {e}")}),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
