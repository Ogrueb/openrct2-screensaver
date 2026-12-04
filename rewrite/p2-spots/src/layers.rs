//! Splitting a grid cell's elements into the height bands that each make a spot.

use std::collections::HashMap;

use crate::scene::{Element, Map};

/// What one tile contributes to a layer.
#[derive(Clone, Debug)]
pub struct Column {
    /// Index into `Map::tiles`.
    pub tile: usize,
    pub still: f64,
    pub active: f64,
    /// World height of the highest clearance.
    pub top: i64,
    /// Base heights weighted by `still` and `active`.
    pub still_base: f64,
    pub active_base: f64,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub columns: Vec<Column>,
    /// Lowest and highest base height, in height steps.
    pub lo: u8,
    pub hi: u8,
}

struct Placed<'a> {
    tile: usize,
    x: i64,
    y: i64,
    element: &'a Element,
}

/// Splits where base heights leave an empty band taller than `gap` steps; a layer taller than `window`
/// steps is sliced into windows that tall, half a window apart (starting on a multiple of half a window
/// when `fixed`).
pub fn cell_layers(map: &Map, tiles: &[usize], gap: f64, window: f64, fixed: bool) -> Vec<Layer> {
    let mut elements: Vec<Placed> = tiles
        .iter()
        .flat_map(|&tile| {
            let t = &map.tiles[tile];
            t.elements.iter().map(move |element| Placed { tile, x: t.x, y: t.y, element })
        })
        .collect();
    elements.sort_by_key(|p| (p.element.base, p.element.clear, p.x, p.y, p.element.kind));

    let mut bands: Vec<Vec<&Placed>> = Vec::new();
    let mut reach: Option<u8> = None;
    for p in &elements {
        if let Some(top) = reach {
            if f64::from(p.element.base) - f64::from(top) > gap {
                reach = None;
            }
        }
        match (reach, bands.last_mut()) {
            (Some(_), Some(band)) => band.push(p),
            _ => bands.push(vec![p]),
        }
        reach = Some(reach.map_or(p.element.clear, |r| r.max(p.element.clear)));
    }

    let mut parts: Vec<Vec<&Placed>> = Vec::new();
    for band in bands {
        let lo = f64::from(band[0].element.base);
        let hi = band.iter().map(|p| f64::from(p.element.clear)).fold(0.0, f64::max);
        if hi - lo <= window {
            parts.push(band);
            continue;
        }
        let mut start = if fixed { lo - lo.rem_euclid(window / 2.0) } else { lo };
        loop {
            parts.push(
                band.iter()
                    .copied()
                    .filter(|p| start <= f64::from(p.element.base) && f64::from(p.element.base) < start + window)
                    .collect(),
            );
            if start + window >= hi {
                break;
            }
            start += window / 2.0;
        }
    }
    parts.into_iter().filter_map(|part| column_sums(&part)).collect()
}

fn column_sums(part: &[&Placed]) -> Option<Layer> {
    let mut slot: HashMap<usize, usize> = HashMap::new();
    let mut columns: Vec<Column> = Vec::new();
    for p in part {
        let at = *slot.entry(p.tile).or_insert_with(|| {
            columns.push(Column { tile: p.tile, still: 0.0, active: 0.0, top: 0, still_base: 0.0, active_base: 0.0 });
            columns.len() - 1
        });
        let split = p.element.split();
        let base = f64::from(p.element.base);
        let c = &mut columns[at];
        c.active += split.active;
        c.active_base += base * split.active;
        c.still += split.still;
        c.still_base += base * split.still;
        c.top = c.top.max(i64::from(p.element.clear) * 8);
    }
    let lo = part.iter().map(|p| p.element.base).min()?;
    let hi = part.iter().map(|p| p.element.base).max()?;
    Some(Layer { columns, lo, hi })
}
