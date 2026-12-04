//! Whether the content of a tile is hidden by what stands nearer the camera.

use std::collections::HashSet;

use crate::scene::Map;

/// Tile step toward the camera, per rotation.
const TOWARD_CAMERA: [(i64, i64); 4] = [(1, 1), (-1, 1), (-1, -1), (1, -1)];

/// A spot's own elements, which do not count as hiding it: its tiles and the base-height span of its layer.
pub struct Own<'a> {
    pub tiles: &'a HashSet<usize>,
    pub lo: u8,
    pub hi: u8,
}

/// Whether something on the tile occupies world height `h`: the ground, or an element.
fn occupies(map: &Map, x: i64, y: i64, h: i64, own: Option<&Own>) -> bool {
    if map.ground(x, y).is_some_and(|g| i64::from(g) * 8 > h) {
        return true;
    }
    let Some(index) = map.tile_index(x, y) else {
        return false;
    };
    let mine = own.filter(|o| o.tiles.contains(&index));
    map.tiles[index].elements.iter().any(|e| {
        i64::from(e.base) * 8 <= h
            && h < i64::from(e.clear) * 8
            && !mine.is_some_and(|o| o.lo <= e.base && e.base <= o.hi)
    })
}

/// A tile k steps nearer the camera is drawn 32 * k lower on screen, so whatever it holds at
/// `top + 32 * k` covers the content up to `top` of the tile at (x, y).
pub fn is_hidden(map: &Map, x: i64, y: i64, top: i64, rotation: u32, max_top: i64, own: Option<&Own>) -> bool {
    let (fx, fy) = TOWARD_CAMERA[(rotation & 3) as usize];
    let steps = (max_top - top).div_euclid(32);
    (1..=steps).any(|k| occupies(map, x + fx * k, y + fy * k, top + 32 * k, own))
}
