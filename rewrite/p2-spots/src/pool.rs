//! The scored candidates the picker chooses from: every spot at every zoom level, seen from each angle.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::bounds::{content_bounds, detailed_tiles, fill_screen, overview_zoom, Bounds, OVERVIEW_SCREEN};
use crate::exact::ExactSum;
use crate::error::{Result, SpotsError};
use crate::fill::Rasters;
use crate::layers::{cell_layers, Layer};
use crate::occlusion::{is_hidden, Own};
use crate::options::Options;
use crate::scene::Map;

#[derive(Clone, Debug)]
pub struct Overview {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub zoom: i32,
}

/// A spot seen from one angle.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// The spot's score times what is seen, the angle's bias and the relative frame fill.
    pub score: f64,
    pub aim: [f64; 3],
    pub cell: i64,
    /// `None` unless the rotation mode is "auto".
    pub rotation: Option<u32>,
    pub spot_score: f64,
    pub seen: f64,
    pub active: f64,
    pub spot: [f64; 3],
    pub fill: f64,
}

#[derive(Debug)]
pub struct Pool {
    pub bounds: Bounds,
    pub overview: Overview,
    pub detailed: Vec<usize>,
    pub size: i64,
    /// Candidates per zoom level; a level with spots but no candidate keeps an empty list.
    pub levels: BTreeMap<i32, Vec<Candidate>>,
    /// The painted map, when the options ask for frame fills.
    pub rasters: Option<Rasters>,
}

/// Weights of static scenery and of active elements (rides, track, paths), set so the active ones make up
/// `activity` of the total.
struct Balance {
    still: f64,
    active: f64,
}

impl Balance {
    fn new(map: &Map, detailed: &[usize], activity: f64) -> Balance {
        let splits = || detailed.iter().flat_map(|&t| map.tiles[t].elements.iter().map(|e| e.split()));
        let active = splits().map(|s| s.active).exact_sum();
        let total = splits().map(|s| s.active + s.still).exact_sum();
        let share = active / if total == 0.0 { 1.0 } else { total };
        if 0.0 < share && share < 1.0 {
            Balance { still: (1.0 - activity) / (1.0 - share), active: activity / share }
        } else {
            Balance { still: 1.0, active: 1.0 }
        }
    }

    fn of_tile(&self, map: &Map, tile: usize) -> f64 {
        map.tiles[tile].elements.iter().map(|e| e.split()).map(|s| s.active * self.active + s.still * self.still).exact_sum()
    }
}

/// Weighted mean position of a set of columns: (x, y, z), z in world units.
struct Anchor {
    x: f64,
    y: f64,
    z: f64,
}

/// Where a view of these columns is centred, leaning toward heavier columns; on the map-anchored grid
/// snapped so a small change in weights leaves it where it was.
struct Aimer<'a> {
    map: &'a Map,
    balance: &'a Balance,
    fixed: bool,
    cell: i64,
    screen_steps: f64,
}

impl Aimer<'_> {
    fn weigh(&self, column: &crate::layers::Column) -> f64 {
        column.still * self.balance.still + column.active * self.balance.active
    }

    fn anchor<'c>(&self, columns: impl Iterator<Item = &'c crate::layers::Column> + Clone) -> Option<Anchor> {
        let weight: f64 = columns.clone().map(|c| self.weigh(c)).exact_sum();
        if weight == 0.0 {
            return None;
        }
        let at = |pick: &dyn Fn(&Self, &crate::layers::Column) -> f64| columns.clone().map(|c| pick(self, c)).exact_sum() / weight;
        let mut a = Anchor {
            x: at(&|s, c| s.map.tiles[c.tile].x as f64 * s.weigh(c)),
            y: at(&|s, c| s.map.tiles[c.tile].y as f64 * s.weigh(c)),
            z: at(&|s, c| c.still_base * s.balance.still + c.active_base * s.balance.active) * 8.0,
        };
        if self.fixed {
            let step = (self.cell as f64 / 4.0).max(1.0);
            a.x = (a.x / step).round_ties_even() * step;
            a.y = (a.y / step).round_ties_even() * step;
            a.z = (a.z / (self.screen_steps * 2.0)).round_ties_even() * self.screen_steps * 2.0;
        }
        Some(a)
    }
}

struct Spot {
    score: f64,
    anchor: Anchor,
    layer: Layer,
    weight: f64,
    active: f64,
}

fn median_of_best_quarter(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| b.total_cmp(a));
    values.truncate((values.len() / 4).max(1));
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

/// `None` for a map with no content.
pub fn build(map: &Map, options: &Options) -> Result<Option<Pool>> {
    let Some(bounds) = content_bounds(map)? else {
        return Ok(None);
    };
    let overview_zoom = overview_zoom(&bounds, 0);
    let overview = Overview {
        x: (bounds.cx - 0.5).round_ties_even() as i64,
        y: (bounds.cy - 0.5).round_ties_even() as i64,
        z: bounds.zm,
        zoom: overview_zoom,
    };
    let detailed = detailed_tiles(map, |x, y| (bounds.x0..=bounds.x1).contains(&x) && (bounds.y0..=bounds.y1).contains(&y));
    let balance = Balance::new(map, &detailed, options.activity);
    let mut tile_weights: Vec<f64> = detailed.iter().map(|&t| balance.of_tile(map, t)).collect();
    tile_weights.sort_by(f64::total_cmp);
    let cap_at = tile_weights.len().saturating_sub(1).min((tile_weights.len() as f64 * options.count_cap) as usize);
    let cap = *tile_weights.get(cap_at).ok_or(SpotsError::Degenerate("no tile in the content box"))?;
    let min_x = detailed.iter().map(|&t| map.tiles[t].x).min().unwrap_or(0);
    let min_y = detailed.iter().map(|&t| map.tiles[t].y).min().unwrap_or(0);
    let (min_x, min_y) = if options.fixed_grid { (0, 0) } else { (min_x, min_y) };
    let size = (bounds.x1 - bounds.x0).max(bounds.y1 - bounds.y0) + 1;
    let saved = options.saved_rotation;
    let auto = options.auto();
    let max_top = map.tiles.iter().map(|t| map.tile_top(t)).max().unwrap_or(0);
    // wide close-ups are only refused when the overview is zoomed out
    let wide_limit = if overview_zoom > 0 { options.wide_limit } else { 0.0 };
    let screen = fill_screen(options);
    let rasters =
        if options.fill_min != 0.0 || options.fill_power != 0.0 { Some(Rasters::paint(map, options)?) } else { None };

    let mut levels = BTreeMap::new();
    // levels no wider than the overview are skipped: that is what it shows
    for zoom in options.zoom_min..=options.zoom_max.min(i64::from(overview_zoom) - 1) {
        let zoom = i32::try_from(zoom).map_err(|_| SpotsError::BadOption("zoom_min"))?;
        // Python's round: halves go to the even neighbour
        let cell = ((options.cell as f64 * 2f64.powi(zoom)).round_ties_even() as i64).max(1);
        if wide_limit != 0.0 && cell as f64 > wide_limit * size as f64 {
            continue; // wide enough to be a second overview
        }
        let mut cells: Vec<Vec<usize>> = Vec::new();
        let mut cell_of: HashMap<(i64, i64, i64), usize> = HashMap::new();
        let offsets = if cell / 2 == 0 { vec![0] } else { vec![0, cell / 2] };
        for offset in offsets {
            for &t in &detailed {
                let tile = &map.tiles[t];
                let key = (offset, (tile.x - min_x + offset).div_euclid(cell), (tile.y - min_y + offset).div_euclid(cell));
                let next = cells.len();
                let slot = *cell_of.entry(key).or_insert(next);
                if slot == next {
                    cells.push(Vec::new());
                }
                cells[slot].push(t);
            }
        }
        let screen_steps = OVERVIEW_SCREEN[1] as f64 * 2f64.powi(zoom) / 8.0; // a screen's height in height steps
        let aimer = Aimer { map, balance: &balance, fixed: options.fixed_grid, cell, screen_steps };
        let mut spots = Vec::new();
        for tiles in &cells {
            for layer in cell_layers(map, tiles, screen_steps * options.layer_gap, screen_steps, options.fixed_grid) {
                let weights: Vec<f64> = layer.columns.iter().map(|c| aimer.weigh(c)).collect();
                let total: f64 = weights.iter().map(|&w| w.min(cap)).exact_sum();
                let weight: f64 = weights.iter().copied().exact_sum();
                let mut score = total * layer.columns.len() as f64 / (cell * cell) as f64;
                let anchor = aimer.anchor(layer.columns.iter()).ok_or(SpotsError::Degenerate("a spot has no weight"))?;
                if options.jitter != 0.0 {
                    let key = format!(
                        "{}:{}:{}:{}:{}",
                        options.jitter_seed,
                        zoom,
                        anchor.x.round_ties_even() as i64,
                        anchor.y.round_ties_even() as i64,
                        (anchor.z / 64.0).round_ties_even() as i64
                    );
                    score *= 1.0 + options.jitter * (2.0 * crate::jitter::random_of(&key) - 1.0);
                }
                let active = layer.columns.iter().map(|c| c.active * balance.active).exact_sum() / weight;
                spots.push(Spot { score, anchor, layer, weight, active });
            }
        }
        if spots.is_empty() {
            continue;
        }
        let reference = median_of_best_quarter(spots.iter().map(|s| s.score).collect());
        if reference == 0.0 {
            return Err(SpotsError::Degenerate("the best spots score nothing"));
        }
        let mut candidates: Vec<Candidate> = Vec::new();
        for spot in &spots {
            let score = spot.score / reference;
            if score < options.min_score {
                continue;
            }
            let members: HashSet<usize> = spot.layer.columns.iter().map(|c| c.tile).collect();
            let own = Own { tiles: &members, lo: spot.layer.lo, hi: spot.layer.hi };
            let own = options.hide_own.then_some(&own);
            let angles: Vec<Option<u32>> = if auto { (0..4).map(Some).collect() } else { vec![None] };
            for r in angles {
                let bias = match r {
                    Some(r) => options.angle_bias(r)?,
                    None => 1.0,
                };
                if bias <= 0.0 {
                    continue;
                }
                let hidden_at = |column: &crate::layers::Column, r: u32| {
                    let t = &map.tiles[column.tile];
                    is_hidden(map, t.x, t.y, column.top, r, max_top, own)
                };
                let mut seen = 1.0;
                let mut hidden_flags: Vec<bool> = Vec::new();
                if let Some(r) = r {
                    hidden_flags = spot.layer.columns.iter().map(|c| hidden_at(c, r)).collect();
                    let (hidden, whole) = if options.hide_weighted {
                        let weigh = |c: &crate::layers::Column| aimer.weigh(c);
                        (spot.layer.columns.iter().zip(&hidden_flags).filter(|(_, &h)| h).map(|(c, _)| weigh(c)).exact_sum(), spot.weight)
                    } else {
                        (
                            spot.layer.columns.iter().zip(&hidden_flags).filter(|(_, &h)| h).map(|(c, _)| c.still + c.active).exact_sum(),
                            spot.layer.columns.iter().map(|c| c.still + c.active).exact_sum(),
                        )
                    };
                    if whole == 0.0 {
                        return Err(SpotsError::Degenerate("a spot has no elements"));
                    }
                    seen = 1.0 - hidden / whole;
                }
                let mut aim = [spot.anchor.x, spot.anchor.y, spot.anchor.z];
                if r.is_some() && options.aim_visible && 0.0 < seen && seen < 1.0 {
                    // centred on what this angle shows
                    let shown = spot.layer.columns.iter().zip(&hidden_flags).filter(|(_, &h)| !h).map(|(c, _)| c);
                    if let Some(a) = aimer.anchor(shown) {
                        aim = [a.x, a.y, a.z];
                    }
                }
                let mut fill = 1.0;
                if let Some(rasters) = &rasters {
                    fill = rasters.fill(r.unwrap_or(saved), aim, zoom, screen, options.fill_land);
                    if fill < options.fill_min {
                        continue;
                    }
                }
                candidates.push(Candidate {
                    score: score * seen * bias,
                    aim,
                    cell,
                    rotation: r,
                    spot_score: score,
                    seen,
                    active: spot.active,
                    spot: [spot.anchor.x, spot.anchor.y, spot.anchor.z],
                    fill,
                });
            }
        }
        if rasters.is_some() && !candidates.is_empty() {
            // relative to the level's own best quarter: a wide window always holds more void than a close one
            let reference = match median_of_best_quarter(candidates.iter().map(|c| c.fill).collect()) {
                0.0 => 1.0,
                m => m,
            };
            for c in &mut candidates {
                c.score *= (c.fill / reference).min(1.0).powf(options.fill_power);
            }
        }
        levels.insert(zoom, candidates);
    }
    Ok(Some(Pool { bounds, overview, detailed, size, levels, rasters }))
}
