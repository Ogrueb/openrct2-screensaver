//! A park's points of interest: its spot close-ups, its towers and its scripted animations.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use spots::picks::{self, Pick};
use spots::pool::Pool;
use spots::scene::{Map, Tile};

use crate::error::{Result, ViewError};
use crate::generate::close_view;
use crate::options::{DistrictOptions, ViewOptions};
use crate::pyround::{round_int, round_to};

/// Screen pixels of height difference that count as one tile apart.
const HEIGHT_PER_TILE: f64 = 16.0;
/// The window height tower zooms are chosen for.
const TOWER_SCREEN_HEIGHT: f64 = 1080.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Spot,
    Tower,
    Animation,
}

/// A point of interest. Which of the optional members is set depends on the kind.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Point {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub zoom: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i64>,
    pub kind: Kind,
    pub cell: i64,
    pub score: f64,
    pub active: f64,
    /// Spots: how far the point was moved onto a built tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<f64>,
    /// Towers: height in steps, tiles and elements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiles: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elements: Option<i64>,
    /// Animations: the animation's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Tiles in the map's tile order, with the highest of each tile's own elements that belongs to the structure
/// standing there.
pub type Tops = Vec<((i64, i64), i64)>;

/// The map without the elements under shallow water: where the water stands above the ground by up to `depth`
/// steps, only elements reaching above it stay (and a tile left with none is dropped).
pub fn above_water(map: &mut Map, depth: i64) -> Result<()> {
    let tiles = std::mem::take(&mut map.tiles);
    let mut kept = Vec::with_capacity(tiles.len());
    for mut tile in tiles {
        let (ground, level) = map.ground_and_water(tile.x, tile.y)?;
        let (ground, water) = (i64::from(ground), i64::from(level));
        if ground < water && water <= ground + depth {
            tile.elements.retain(|e| e.clear > level);
            if tile.elements.is_empty() {
                continue;
            }
            tile.base_sum = tile.elements.iter().map(|e| u32::from(e.base)).sum();
            tile.top = tile.elements.iter().map(|e| e.clear).max().unwrap_or(0);
        }
        kept.push(tile);
    }
    map.replace_tiles(kept)?;
    Ok(())
}

fn ground_of(map: &Map, tile: &Tile) -> i64 {
    i64::from(map.ground(tile.x, tile.y).unwrap_or(0))
}

/// Each tile's built top. The structure's height spans come from the elements within `reach` tiles and the
/// terrain around, piled up from the tile's ground until a gap of more than `gap` steps.
pub fn built_tops(map: &Map, gap: i64, reach: i64) -> Tops {
    let mut tops = Vec::with_capacity(map.tiles.len());
    for tile in &map.tiles {
        let mut spans: Vec<(i64, i64)> = Vec::new();
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                let (ux, uy) = (tile.x + dx, tile.y + dy);
                if let Some(i) = map.tile_index(ux, uy) {
                    spans.extend(map.tiles[i].elements.iter().map(|e| (i64::from(e.base), i64::from(e.clear))));
                }
                if let Some(g) = map.ground(ux, uy) {
                    spans.push((0, i64::from(g)));
                }
            }
        }
        spans.sort_unstable();
        let ground = ground_of(map, tile);
        let mut limit = ground;
        for (base, clearance) in spans {
            if base > limit + gap {
                break;
            }
            limit = limit.max(clearance);
        }
        let top = tile.elements.iter().map(|e| i64::from(e.clear)).filter(|&c| c <= limit).max().unwrap_or(ground);
        tops.push(((tile.x, tile.y), top));
    }
    tops
}

/// The distance between two points in tiles, a tile of height counting `HEIGHT_PER_TILE` pixels.
pub fn distance(a: &Point, b: &Point) -> f64 {
    ((a.x - b.x).abs() as f64).max((a.y - b.y).abs() as f64).max(((a.z - b.z).abs() as f64) / HEIGHT_PER_TILE)
}

/// The nearest built tile to (x, y) within `limit` tiles, or (x, y) itself.
pub fn snap(x: i64, y: i64, built: &HashSet<(i64, i64)>, limit: i64) -> (i64, i64) {
    if built.contains(&(x, y)) {
        return (x, y);
    }
    let mut best: Option<(f64, (i64, i64))> = None;
    for dx in -limit..=limit {
        for dy in -limit..=limit {
            let t = (x + dx, y + dy);
            if built.contains(&t) {
                let d = ((dx * dx + dy * dy) as f64).sqrt();
                if best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, t));
                }
            }
        }
    }
    best.map_or((x, y), |(_, t)| t)
}

/// The spot points: the close-ups the picker chooses with a budget of `district_points` views and no second
/// angle on a spot, each moved onto the nearest built tile.
pub fn spot_points(pool: &Pool, map: &Map, opts: &ViewOptions) -> Result<Vec<Point>> {
    let n = opts.detect.points;
    let mut picking = opts.spots.clone();
    picking.count = n;
    picking.base_views = n;
    picking.angle_repeat = 0.0;
    let chosen: Vec<Pick> = picks::choose(pool, &picking)?;
    let built: HashSet<(i64, i64)> = pool.detailed.iter().map(|&t| (map.tiles[t].x, map.tiles[t].y)).collect();
    let mut points = Vec::with_capacity(chosen.len());
    for pick in &chosen {
        let view = close_view(pick);
        let why = match &view.why {
            Some(crate::view::Why::Pick(w)) => w,
            _ => return Err(ViewError::Degenerate("a pick without reasons")),
        };
        let (x, y) = snap(view.x, view.y, &built, 4);
        points.push(Point {
            x,
            y,
            z: view.z,
            zoom: view.zoom,
            rotation: view.rotation,
            kind: Kind::Spot,
            cell: ((picking.cell as f64 * 2f64.powi(view.zoom)).round_ties_even() as i64).max(1),
            score: round_to(why.spot * why.seen, 3),
            active: why.active,
            moved: Some(round_to((((x - view.x).pow(2) + (y - view.y).pow(2)) as f64).sqrt(), 1)),
            height: None,
            tiles: None,
            elements: None,
            name: None,
        });
    }
    Ok(points)
}

/// Towers: adjacent tiles whose built top is `tower_height` steps or more above the ground and `tower_rise` above
/// the `tower_ring` percentile of the built tops 2-6 tiles around, one point each at mid-height.
pub fn tower_points(map: &Map, opts: &DistrictOptions) -> Result<Vec<Point>> {
    let tops_list = built_tops(map, opts.tower_gap, 2);
    let tops: HashMap<(i64, i64), i64> = tops_list.iter().copied().collect();
    let ground = |t: (i64, i64)| i64::from(map.ground(t.0, t.1).unwrap_or(0));
    let tall: Vec<(i64, i64)> = tops_list.iter().filter(|&&(t, top)| top - ground(t) >= opts.tower_height).map(|&(t, _)| t).collect();
    let mut sticking: HashSet<(i64, i64)> = HashSet::new();
    for &t in &tall {
        let mut near: Vec<i64> = Vec::with_capacity(160);
        for dx in -6..=6i64 {
            for dy in -6..=6i64 {
                if dx.abs().max(dy.abs()) > 1 {
                    near.push(tops.get(&(t.0 + dx, t.1 + dy)).copied().unwrap_or_else(|| ground(t)));
                }
            }
        }
        near.sort_unstable();
        let len = near.len() as i64;
        let mut at = (len - 1).min((len as f64 * opts.tower_ring) as i64);
        if at < 0 {
            at += len; // a negative index counts from the end
        }
        let around = usize::try_from(at).ok().and_then(|i| near.get(i)).ok_or(ViewError::Degenerate("tower_ring"))?;
        if tops[&t] - around >= opts.tower_rise {
            sticking.insert(t);
        }
    }
    let mut starts: Vec<(i64, i64)> = sticking.iter().copied().collect();
    starts.sort_unstable();
    let mut seen: HashSet<(i64, i64)> = HashSet::new();
    let mut towers: Vec<Point> = Vec::new();
    let reach = opts.tower_merge;
    for start in starts {
        if seen.contains(&start) {
            continue;
        }
        let mut stack = vec![start];
        let mut cluster: Vec<(i64, i64)> = Vec::new();
        while let Some(t) = stack.pop() {
            if seen.contains(&t) || !sticking.contains(&t) {
                continue;
            }
            seen.insert(t);
            cluster.push(t);
            for dx in -reach..=reach {
                for dy in -reach..=reach {
                    if dx != 0 || dy != 0 {
                        stack.push((t.0 + dx, t.1 + dy));
                    }
                }
            }
        }
        let mut top = cluster.iter().map(|t| tops[t]).max().unwrap_or(0);
        let base = cluster.iter().map(|&t| ground(t)).min().unwrap_or(0);
        // the crown: a spire's top piece may sit above a gap wider than tower_gap on the tower's tiles
        let mut own: HashSet<(i64, i64)> = HashSet::new();
        for t in &cluster {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    own.insert((t.0 + dx, t.1 + dy));
                }
            }
        }
        let mut above: Vec<(i64, i64)> = Vec::new();
        for t in &own {
            if let Some(i) = map.tile_index(t.0, t.1) {
                above.extend(map.tiles[i].elements.iter().map(|e| (i64::from(e.base), i64::from(e.clear))).filter(|&(_, c)| c > top));
            }
        }
        above.sort_unstable();
        for (b, c) in above {
            if b > top + opts.tower_crown {
                break;
            }
            top = top.max(c);
        }
        let elements: i64 = cluster.iter().map(|&t| map.tile_index(t.0, t.1).map_or(0, |i| map.tiles[i].elements.len() as i64)).sum();
        let count = cluster.len() as f64;
        let x = round_int(cluster.iter().map(|t| t.0).sum::<i64>() as f64 / count);
        let y = round_int(cluster.iter().map(|t| t.1).sum::<i64>() as f64 / count);
        let height_px = ((top - base) * 8) as f64; // world units are screen pixels at zoom 0
        let mut zoom = -2;
        while zoom < 1 && height_px + 96.0 > 0.8 * TOWER_SCREEN_HEIGHT * 2f64.powi(zoom) {
            zoom += 1;
        }
        towers.push(Point {
            x,
            y,
            z: (top + base) * 4,
            zoom,
            rotation: None,
            kind: Kind::Tower,
            cell: ((32.0 * 2f64.powi(zoom)).round_ties_even() as i64).max(1),
            score: 1.0,
            active: 0.0,
            moved: None,
            height: Some(top - base),
            tiles: Some(cluster.len() as i64),
            elements: Some(elements),
            name: None,
        });
    }
    towers.sort_by_key(|t| std::cmp::Reverse(t.height));
    if let Some(tallest) = towers.first().and_then(|t| t.height) {
        towers.retain(|t| t.height.unwrap_or(0) as f64 >= opts.tower_share * tallest as f64);
    }
    Ok(towers)
}

/// A scripted animation's view.
#[derive(Clone, Debug, Deserialize)]
pub struct AnimationView {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub zoom: i32,
    pub rotation: i64,
    pub animation: String,
}

pub fn animation_points(animations: &[AnimationView]) -> Vec<Point> {
    animations
        .iter()
        .map(|v| Point {
            x: v.x,
            y: v.y,
            z: v.z,
            zoom: v.zoom,
            rotation: Some(v.rotation),
            kind: Kind::Animation,
            cell: ((32.0 * 2f64.powi(v.zoom)).round_ties_even() as i64).max(1),
            score: 1.0,
            active: 1.0,
            moved: None,
            height: None,
            tiles: None,
            elements: None,
            name: Some(v.animation.clone()),
        })
        .collect()
}
