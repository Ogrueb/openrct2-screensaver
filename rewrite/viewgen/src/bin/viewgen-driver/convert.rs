//! Tagged JSON to the library's types and back.

use rctcall::tagged;
use rctcall::Failure;
use serde_json::{json, Map, Value};
use spots::bounds::Bounds;
use spots::pool::{Candidate, Overview, Pool};
use spots::scene::Map as TileMap;
use viewgen::view::View;

pub type Fallible<T> = Result<T, Failure>;

pub fn bad(what: &str) -> Failure {
    Failure::Raised(what.to_string())
}

/// The value with tuples as plain lists (sets, dicts and references stay as they are).
pub fn plain(v: &Value) -> Value {
    match v {
        Value::Array(items) => Value::Array(items.iter().map(plain).collect()),
        Value::Object(m) => {
            if m.len() == 1 {
                if let Some(items) = m.get("__tuple__") {
                    return plain(items);
                }
            }
            Value::Object(m.iter().map(|(k, x)| (k.clone(), plain(x))).collect())
        }
        other => other.clone(),
    }
}

pub fn float(v: &Value) -> Fallible<f64> {
    tagged::float(v).ok_or_else(|| bad("not a number"))
}

pub fn int(v: &Value) -> Fallible<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)).ok_or_else(|| bad("not an integer"))
}

pub fn list(v: &Value) -> Fallible<&Vec<Value>> {
    tagged::items(v).ok_or_else(|| bad("not a list"))
}

pub fn pair(v: &Value) -> Fallible<(i64, i64)> {
    match list(v)?.as_slice() {
        [a, b] => Ok((int(a)?, int(b)?)),
        _ => Err(bad("not a pair")),
    }
}

pub fn views_from(v: &Value) -> Fallible<Vec<View>> {
    serde_json::from_value(plain(v)).map_err(|e| Failure::Raised(format!("views: {e}")))
}

pub fn views_to(views: &[View]) -> Fallible<Value> {
    serde_json::to_value(views).map_err(|e| Failure::Raised(e.to_string()))
}

/// A dict: a plain empty object when empty (as a Python dict without items encodes), else the tagged form.
pub fn dict(pairs: Vec<(Value, Value)>) -> Value {
    if pairs.is_empty() {
        json!({})
    } else {
        tagged::dict(pairs)
    }
}

pub fn bounds_from(v: &Value) -> Fallible<Bounds> {
    let at = |k: &str| v.get(k).ok_or_else(|| bad("bounds member missing"));
    Ok(Bounds {
        x0: int(at("x0")?)?,
        y0: int(at("y0")?)?,
        x1: int(at("x1")?)?,
        y1: int(at("y1")?)?,
        z0: int(at("z0")?)?,
        z1: int(at("z1")?)?,
        cx: float(at("cx")?)?,
        cy: float(at("cy")?)?,
        zm: int(at("zm")?)?,
    })
}

pub fn bounds_to(b: &Bounds) -> Value {
    json!({"x0": b.x0, "y0": b.y0, "x1": b.x1, "y1": b.y1, "z0": b.z0, "z1": b.z1, "cx": b.cx, "cy": b.cy, "zm": b.zm})
}

fn triple(v: &Value) -> Fallible<[f64; 3]> {
    match list(v)?.as_slice() {
        [a, b, c] => Ok([float(a)?, float(b)?, float(c)?]),
        _ => Err(bad("not a triple")),
    }
}

fn candidate_from(v: &Value) -> Fallible<Candidate> {
    let items = list(v)?;
    if items.len() != 11 {
        return Err(bad("a candidate has eleven members"));
    }
    let rotation = match &items[5] {
        Value::Null => None,
        r => Some(u32::try_from(int(r)?).map_err(|_| bad("rotation"))?),
    };
    Ok(Candidate {
        score: float(&items[0])?,
        aim: [float(&items[1])?, float(&items[2])?, float(&items[3])?],
        cell: int(&items[4])?,
        rotation,
        spot_score: float(&items[6])?,
        seen: float(&items[7])?,
        active: float(&items[8])?,
        spot: triple(&items[9])?,
        fill: float(&items[10])?,
    })
}

/// The pool a stage was given. Its tiles are looked up on the park's map; its rasters are not held here.
pub fn pool_from(v: &Value, map: &TileMap) -> Fallible<Pool> {
    let at = |k: &str| v.get(k).ok_or_else(|| bad("pool member missing"));
    let overview = match list(at("views")?)?.first() {
        Some(o) => Overview {
            x: int(o.get("x").ok_or_else(|| bad("overview"))?)?,
            y: int(o.get("y").ok_or_else(|| bad("overview"))?)?,
            z: int(o.get("z").ok_or_else(|| bad("overview"))?)?,
            zoom: int(o.get("zoom").ok_or_else(|| bad("overview"))?)? as i32,
        },
        None => return Err(bad("the pool has no overview")),
    };
    let mut detailed = Vec::new();
    for (key, _) in tagged::pairs(at("detailed")?).ok_or_else(|| bad("detailed"))? {
        let (x, y) = pair(&key)?;
        detailed.push(map.tile_index(x, y).ok_or_else(|| bad("a detailed tile is not built"))?);
    }
    let mut levels = std::collections::BTreeMap::new();
    for (zoom, cells) in tagged::pairs(at("levels")?).ok_or_else(|| bad("levels"))? {
        let cells = list(cells)?.iter().map(candidate_from).collect::<Fallible<Vec<_>>>()?;
        levels.insert(int(&zoom)? as i32, cells);
    }
    Ok(Pool { bounds: bounds_from(at("bounds")?)?, overview, detailed, size: int(at("size")?)?, levels, rasters: None })
}

fn candidate_to(c: &Candidate) -> Value {
    json!([c.score, c.aim[0], c.aim[1], c.aim[2], c.cell, c.rotation, c.spot_score, c.seen, c.active, c.spot, c.fill])
}

/// The pool as `spot_pool` returns it, the rasters named by reference.
pub fn pool_to(pool: &Pool, map: &TileMap, opts: &viewgen::ViewOptions) -> Value {
    let detailed = pool
        .detailed
        .iter()
        .map(|&t| (tagged::tuple(vec![json!(map.tiles[t].x), json!(map.tiles[t].y)]), json!(map.tiles[t].elements.len())))
        .collect();
    let levels = pool.levels.iter().map(|(zoom, cells)| (json!(zoom), Value::Array(cells.iter().map(candidate_to).collect()))).collect();
    let mut m = Map::new();
    m.insert("bounds".into(), bounds_to(&pool.bounds));
    m.insert("views".into(), json!([viewgen::generate::overview_view(pool)]));
    m.insert("detailed".into(), dict(detailed));
    m.insert("size".into(), json!(pool.size));
    m.insert("levels".into(), dict(levels));
    m.insert("saved".into(), json!(opts.spots.saved_rotation));
    m.insert("auto".into(), json!(opts.spots.auto()));
    m.insert("base_cell".into(), json!(opts.spots.cell));
    m.insert("falloff_by_cell".into(), json!(opts.spots.falloff_by_cell));
    m.insert("tie_margin".into(), json!(opts.spots.tie_margin));
    m.insert("overview_zoom".into(), json!(pool.overview.zoom));
    m.insert("rasters".into(), if pool.rasters.is_some() { json!({"__ref__": "rasters"}) } else { Value::Null });
    Value::Object(m)
}
