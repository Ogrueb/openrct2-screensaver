//! A ride's visible track as tiles, split into connected parts, and the longest straight run a camera can follow.

use std::collections::{HashMap, HashSet};

use crate::error::Result;
use crate::geometry::ContentBox;
use crate::num::{exact_sum, hypot};
use crate::opts::Opts;

pub type Tile = (i64, i64);
pub type Spot = (i64, i64, i64);

/// Tiles with their track height, in the order they were first seen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tiles {
    items: Vec<(Tile, i64)>,
    index: HashMap<Tile, usize>,
}

impl Tiles {
    pub fn new() -> Tiles {
        Tiles::default()
    }

    pub fn from_pairs(pairs: impl IntoIterator<Item = (Tile, i64)>) -> Tiles {
        let mut tiles = Tiles::new();
        for (tile, z) in pairs {
            tiles.set(tile, z);
        }
        tiles
    }

    /// Sets a tile's height; an existing tile keeps its place.
    pub fn set(&mut self, tile: Tile, z: i64) {
        match self.index.get(&tile) {
            Some(&i) => self.items[i].1 = z,
            None => {
                self.index.insert(tile, self.items.len());
                self.items.push((tile, z));
            }
        }
    }

    pub fn get(&self, tile: &Tile) -> Option<i64> {
        self.index.get(tile).map(|&i| self.items[i].1)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Tile, i64)> + '_ {
        self.items.iter().copied()
    }
}

/// Tiles split into connected parts (king's-move adjacency), largest first; equal parts keep the order found.
pub fn track_parts(tiles: &Tiles) -> Vec<Tiles> {
    let mut left: Vec<Option<(Tile, i64)>> = tiles.items.iter().copied().map(Some).collect();
    let mut at: HashMap<Tile, usize> = tiles.index.clone();
    let mut parts = Vec::new();
    let mut first = 0;
    loop {
        while first < left.len() && left[first].is_none() {
            first += 1;
        }
        let Some((start, z)) = left.get(first).copied().flatten() else {
            break;
        };
        left[first] = None;
        at.remove(&start);
        let mut part = Tiles::from_pairs([(start, z)]);
        let mut queue = vec![start];
        while let Some((x, y)) = queue.pop() {
            for nx in x - 1..=x + 1 {
                for ny in y - 1..=y + 1 {
                    if let Some(i) = at.remove(&(nx, ny)) {
                        if let Some((tile, z)) = left[i].take() {
                            part.set(tile, z);
                            queue.push(tile);
                        }
                    }
                }
            }
        }
        parts.push(part);
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    parts
}

/// A run along a part: its chord, the two end tiles with their heights, and the tiles between (end to start).
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub chord: f64,
    pub a: Spot,
    pub b: Spot,
    pub path: Vec<Tile>,
}

struct Pair {
    chord: f64,
    a: Spot,
    b: Spot,
}

/// The longest run of a track part a camera can follow in a straight line: the two tiles furthest apart
/// inside the content box (chord at least `ride_run`) joined by a path of adjacent track tiles that keeps
/// within `ride_band` tiles of the line between them (and that many tiles' height of it) and is at most
/// `ride_detour` times as long as the chord. `accept` may turn a run down; the next longest is then tried.
pub fn track_run(
    tiles: &Tiles,
    area: &ContentBox,
    opts: &Opts,
    mut accept: impl FnMut(f64, Spot, Spot, &[Tile]) -> Result<bool>,
) -> Result<Option<Run>> {
    let (least, band, detour) = (opts.ride_run, opts.ride_band, opts.ride_detour);
    let mut points: Vec<(Tile, i64)> = tiles
        .iter()
        .filter(|((x, y), _)| area.x0 <= *x && *x <= area.x1 && area.y0 <= *y && *y <= area.y1)
        .collect();
    points.sort();
    let mut pairs = Vec::new();
    for (i, &((x0, y0), z0)) in points.iter().enumerate() {
        for &((x1, y1), z1) in &points[i + 1..] {
            let chord = hypot((x1 - x0) as f64, (y1 - y0) as f64);
            if chord >= least {
                pairs.push(Pair { chord, a: (x0, y0, z0), b: (x1, y1, z1) });
            }
        }
    }
    // largest first, ties by the later members of the tuple, as a reverse sort of the tuples
    pairs.sort_by(|p, q| {
        q.chord
            .partial_cmp(&p.chord)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| q.a.cmp(&p.a))
            .then_with(|| q.b.cmp(&p.b))
    });
    let reach = band.ceil() as i64;
    let mut mask: HashSet<Tile> = HashSet::new();
    for (x, y) in tiles.iter().map(|(t, _)| t) {
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                if hypot(dx as f64, dy as f64) <= band {
                    mask.insert((x + dx, y + dy));
                }
            }
        }
    }
    for Pair { chord, a, b } in pairs {
        let ((x0, y0, z0), (x1, y1, z1)) = (a, b);
        let (ux, uy) = ((x1 - x0) as f64 / chord, (y1 - y0) as f64 / chord);
        let steps = chord.ceil() as i64;
        let leaves = (1..steps).any(|k| {
            let px = x0 as f64 + ((x1 - x0) * k) as f64 / steps as f64;
            let py = y0 as f64 + ((y1 - y0) * k) as f64 / steps as f64;
            !mask.contains(&(px.round_ties_even() as i64, py.round_ties_even() as i64))
        });
        if leaves {
            continue;
        }
        let near = |t: Tile, z: i64| {
            let along = (t.0 - x0) as f64 * ux + (t.1 - y0) as f64 * uy;
            if along < -band || along > chord + band {
                return false;
            }
            if ((t.0 - x0) as f64 * uy - (t.1 - y0) as f64 * ux).abs() > band {
                return false;
            }
            let line = z0 as f64 + (z1 - z0) as f64 * (along / chord).clamp(0.0, 1.0);
            (z as f64 - line).abs() <= band * 32.0
        };
        let (start, goal) = ((x0, y0), (x1, y1));
        let mut prev: HashMap<Tile, Option<Tile>> = HashMap::from([(start, None)]);
        let mut queue = vec![start];
        while !queue.is_empty() && !prev.contains_key(&goal) {
            let mut next = Vec::new();
            for &(x, y) in &queue {
                for nx in x - 1..=x + 1 {
                    for ny in y - 1..=y + 1 {
                        let t = (nx, ny);
                        if prev.contains_key(&t) {
                            continue;
                        }
                        if let Some(z) = tiles.get(&t) {
                            if near(t, z) {
                                prev.insert(t, Some((x, y)));
                                next.push(t);
                            }
                        }
                    }
                }
            }
            queue = next;
        }
        if !prev.contains_key(&goal) {
            continue;
        }
        let mut path = Vec::new();
        let mut at = Some(goal);
        while let Some(t) = at {
            path.push(t);
            at = prev.get(&t).copied().flatten();
        }
        let length = exact_sum(path.windows(2).map(|w| hypot((w[1].0 - w[0].0) as f64, (w[1].1 - w[0].1) as f64)));
        if length <= detour * chord && accept(chord, a, b, &path)? {
            return Ok(Some(Run { chord, a, b, path }));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_largest_first_and_keep_discovery_order() {
        let tiles = Tiles::from_pairs([((0, 0), 1), ((9, 9), 2), ((1, 1), 3), ((2, 2), 4)]);
        let parts = track_parts(&tiles);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].iter().collect::<Vec<_>>(), vec![((0, 0), 1), ((1, 1), 3), ((2, 2), 4)]);
        assert_eq!(parts[1].len(), 1);
    }
}
