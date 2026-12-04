//! The grid method: the densest cells of a fixed grid.

use std::collections::HashMap;

use spots::scene::Map;

use crate::pyround::round_int;

/// A view of the grid method: where it looks, with no angle or zoom.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct GridView {
    pub x: i64,
    pub y: i64,
    pub z: i64,
}

/// Picks the densest grid cells of `cell` tiles and centres a view on each cell's element centroid, at the
/// elements' mean height. `count` views at most, none under `min_score` of the best cell.
pub fn grid_views(map: &Map, cell: i64, count: i64, min_score: f64) -> Vec<GridView> {
    let Some(min_x) = map.tiles.iter().map(|t| t.x).min() else {
        return Vec::new();
    };
    let min_y = map.tiles.iter().map(|t| t.y).min().unwrap_or(0);
    let cell = cell.max(1);
    let mut cells: Vec<[i64; 4]> = Vec::new();
    let mut at: HashMap<(i64, i64), usize> = HashMap::new();
    for t in &map.tiles {
        let n = t.elements.len() as i64;
        let key = ((t.x - min_x).div_euclid(cell), (t.y - min_y).div_euclid(cell));
        let slot = *at.entry(key).or_insert_with(|| {
            cells.push([0; 4]);
            cells.len() - 1
        });
        let c = &mut cells[slot];
        c[0] += n;
        c[1] += t.x * n;
        c[2] += t.y * n;
        c[3] += i64::from(t.base_sum);
    }
    cells.sort_by_key(|c| std::cmp::Reverse(c[0]));
    let best = cells[0][0] as f64;
    // a negative count slices from the end, as the Python's `[: count]` does
    let take = if count < 0 { (cells.len() as i64 + count).max(0) as usize } else { (count as usize).min(cells.len()) };
    let mut views = Vec::new();
    for c in cells.iter().take(take) {
        if (c[0] as f64) < best * min_score {
            break;
        }
        let total = c[0] as f64;
        views.push(GridView { x: round_int(c[1] as f64 / total), y: round_int(c[2] as f64 / total), z: round_int(c[3] as f64 / total) * 8 });
    }
    views
}
