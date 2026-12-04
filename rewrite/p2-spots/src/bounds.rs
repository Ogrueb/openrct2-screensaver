//! The box around a park's built content, and the zoom levels that fit it on a screen.

use crate::exact::ExactSum;
use crate::error::{Result, SpotsError};
use crate::options::Options;
use crate::scene::Map;

/// The share of the weight ignored at each end when measuring the extent.
const TRIM: f64 = 0.01;
/// Window the overview's zoom is stored for.
pub const OVERVIEW_SCREEN: [i64; 2] = [1920, 1080];
const MAX_ZOOM: i32 = 3;

#[derive(Clone, Debug)]
pub struct Bounds {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    /// World heights.
    pub z0: i64,
    pub z1: i64,
    /// Centre of the elements, in tile units (a tile's middle is +0.5).
    pub cx: f64,
    pub cy: f64,
    pub zm: i64,
}

/// Lowest and highest value once `TRIM` of the weight is dropped at each end.
fn trimmed_range(mut values: Vec<(i64, u64)>) -> Option<(i64, i64)> {
    values.sort_unstable();
    let total: u64 = values.iter().map(|&(_, w)| w).sum();
    let (mut lo, mut hi, mut seen) = (None, None, 0u64);
    for (value, weight) in values {
        seen += weight;
        if lo.is_none() && seen as f64 > total as f64 * TRIM {
            lo = Some(value);
        }
        if hi.is_none() && seen as f64 >= total as f64 * (1.0 - TRIM) {
            hi = Some(value);
        }
    }
    lo.zip(hi)
}

/// Tiles holding two or more elements, or every tile when none does.
pub fn detailed_tiles(map: &Map, within: impl Fn(i64, i64) -> bool) -> Vec<usize> {
    let all: Vec<usize> = map.tiles.iter().enumerate().filter(|(_, t)| within(t.x, t.y)).map(|(i, _)| i).collect();
    let many: Vec<usize> = all.iter().copied().filter(|&i| map.tiles[i].elements.len() >= 2).collect();
    if many.is_empty() {
        all
    } else {
        many
    }
}

/// `None` for a map with nothing built on it.
pub fn content_bounds(map: &Map) -> Result<Option<Bounds>> {
    if map.tiles.is_empty() {
        return Ok(None);
    }
    let detailed = detailed_tiles(map, |_, _| true);
    // a tile weighs the square of its element count: dense areas count far more than sparse ones
    let weight = |i: usize| (map.tiles[i].elements.len() as u64).pow(2);
    let range = |pick: fn(&crate::scene::Tile) -> i64| {
        trimmed_range(detailed.iter().map(|&i| (pick(&map.tiles[i]), weight(i))).collect())
            .ok_or(SpotsError::Degenerate("no content to measure"))
    };
    let (x0, x1) = range(|t| t.x)?;
    let (y0, y1) = range(|t| t.y)?;
    let inside: Vec<usize> = detailed
        .iter()
        .copied()
        .filter(|&i| (x0..=x1).contains(&map.tiles[i].x) && (y0..=y1).contains(&map.tiles[i].y))
        .collect();
    let empty = || SpotsError::Degenerate("the content box holds no tile");
    let z0 = trimmed_range(
        inside
            .iter()
            .map(|&i| {
                let t = &map.tiles[i];
                (i64::from(map.ground(t.x, t.y).unwrap_or(0)), weight(i))
            })
            .collect(),
    )
    .ok_or_else(empty)?
    .0;
    let z1 = trimmed_range(inside.iter().map(|&i| (i64::from(map.tiles[i].top), weight(i))).collect())
        .ok_or_else(empty)?
        .1;
    let elements: usize = inside.iter().map(|&i| map.tiles[i].elements.len()).sum();
    let mean = |per_tile: &dyn Fn(usize) -> f64| inside.iter().map(|&i| per_tile(i)).exact_sum() / elements as f64;
    let count = |i: usize| map.tiles[i].elements.len() as f64;
    let cx = mean(&|i| (map.tiles[i].x as f64 + 0.5) * count(i));
    let cy = mean(&|i| (map.tiles[i].y as f64 + 0.5) * count(i));
    let zm = mean(&|i| f64::from(map.tiles[i].base_sum));
    Ok(Some(Bounds {
        x0,
        y0,
        x1,
        y1,
        z0: z0 * 8,
        z1: z1 * 8,
        cx: (cx * 100.0).round_ties_even() / 100.0,
        cy: (cy * 100.0).round_ties_even() / 100.0,
        zm: (zm * 8.0).round_ties_even() as i64,
    }))
}

/// A point turned to the camera's angle: the rotated pair (a, b).
pub fn turned(x: f64, y: f64, rotation: u32) -> (f64, f64) {
    match rotation & 3 {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    }
}

/// Screen-space x and y ranges of the content box at a rotation.
fn screen_extent(b: &Bounds, z1: i64, rotation: u32) -> ((i64, i64), (i64, i64)) {
    let mut xs = (i64::MAX, i64::MIN);
    let mut ys = (i64::MAX, i64::MIN);
    for h in [b.z0, z1] {
        for (x, y) in [(b.x0, b.y0), (b.x1 + 1, b.y0), (b.x0, b.y1 + 1), (b.x1 + 1, b.y1 + 1)] {
            let (a, c) = turned(x as f64, y as f64, rotation);
            let (a, c) = (a as i64, c as i64);
            let sx = (c - a) * 32;
            let sy = (a + c) * 16 - h;
            xs = (xs.0.min(sx), xs.1.max(sx));
            ys = (ys.0.min(sy), ys.1.max(sy));
        }
    }
    (xs, ys)
}

/// Closest zoom, -2 to 3, at which the extent fits the screen; the widest when none does.
fn fit_zoom(extent: ((i64, i64), (i64, i64)), screen: [i64; 2]) -> i32 {
    let ((x0, x1), (y0, y1)) = extent;
    (-2..=MAX_ZOOM)
        .find(|&zoom| {
            let scale = 2f64.powi(zoom);
            ((x1 - x0) as f64) <= screen[0] as f64 * scale && ((y1 - y0) as f64) <= screen[1] as f64 * scale
        })
        .unwrap_or(MAX_ZOOM)
}

/// Zoom of the overview. A park whose footprint fits at zoom 0 or closer is shown no wider than zoom 0.
pub fn overview_zoom(b: &Bounds, rotation: u32) -> i32 {
    let full = fit_zoom(screen_extent(b, b.z1, rotation), OVERVIEW_SCREEN);
    if fit_zoom(screen_extent(b, b.z0, rotation), OVERVIEW_SCREEN) <= 0 {
        full.min(0)
    } else {
        full
    }
}

/// The window the frame fills are measured over.
pub fn fill_screen(options: &Options) -> [f64; 2] {
    options.screen.map(|n| (n as f64 * options.fill_window).round_ties_even())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimmed_range_drops_the_light_ends() {
        let mut values: Vec<(i64, u64)> = (0..100).map(|v| (v, 1)).collect();
        values.push((500, 1));
        assert_eq!(trimmed_range(values), Some((1, 99)));
        assert_eq!(trimmed_range(Vec::new()), None);
    }

    #[test]
    fn fit_zoom_takes_the_closest_fit() {
        assert_eq!(fit_zoom(((0, 1000), (0, 500)), [1920, 1080]), 0);
        assert_eq!(fit_zoom(((0, 1_000_000), (0, 10)), [1920, 1080]), MAX_ZOOM);
    }

    #[test]
    fn turned_follows_the_camera() {
        assert_eq!(turned(2.0, 3.0, 1), (3.0, -2.0));
        assert_eq!(turned(2.0, 3.0, 6), (-2.0, -3.0));
    }
}
