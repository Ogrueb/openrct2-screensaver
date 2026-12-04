//! Districts from the continuity of the content: a watershed of the smoothed element density.

use std::collections::HashMap;

use spots::bounds::Bounds;
use spots::exact::ExactSum;
use spots::scene::Map;

use crate::error::{Result, ViewError};
use crate::options::DistrictOptions;
use crate::points::{distance, Point};
use crate::pyset::IntSet;

/// Border added around the content box on the density map.
const MARGIN: i64 = 4;
/// The map's side, for indexing the ground heights.
const GRID: i64 = 1001;

/// Separable gaussian blur of a `w` × `h` row-major grid of floats; cells past the edge count as zero.
pub fn gaussian_blur(grid: &[f64], w: usize, h: usize, sigma: f64) -> Result<Vec<f64>> {
    if grid.len() < w * h {
        return Err(ViewError::Degenerate("grid shorter than its size"));
    }
    let radius = ((3.0 * sigma) as i64).max(1) as usize;
    let kernel: Vec<f64> = (-(radius as i64)..=radius as i64).map(|k| (-0.5 * (k as f64 / sigma) * (k as f64 / sigma)).exp()).collect();
    let total: f64 = kernel.iter().copied().exact_sum();
    let kernel: Vec<f64> = kernel.iter().map(|k| k / total).collect();
    let mut tmp = vec![0.0; w * h];
    for y in 0..h {
        let row = &grid[y * w..(y + 1) * w];
        for x in 0..w {
            let mut s = 0.0;
            for (k, kv) in kernel.iter().enumerate() {
                let xx = (x + k) as i64 - radius as i64;
                if (0..w as i64).contains(&xx) {
                    s += row[xx as usize] * kv;
                }
            }
            tmp[y * w + x] = s;
        }
    }
    let mut out = vec![0.0; w * h];
    for x in 0..w {
        for y in 0..h {
            let mut s = 0.0;
            for (k, kv) in kernel.iter().enumerate() {
                let yy = (y + k) as i64 - radius as i64;
                if (0..h as i64).contains(&yy) {
                    s += tmp[yy as usize * w + x] * kv;
                }
            }
            out[y * w + x] = s;
        }
    }
    Ok(out)
}

/// The watershed before any merging.
#[derive(Debug, Default)]
pub struct Basins {
    /// Each labelled tile's basin, in the density map's row-major order.
    pub labels: Vec<((i64, i64), usize)>,
    /// Basin number and the density at its peak.
    pub peaks: Vec<(usize, f64)>,
    /// The highest crossing density between each pair of neighbouring basins, in the order first met.
    pub saddles: Vec<((usize, usize), f64)>,
}

/// Watershed of the smoothed element density over the content box (plus a margin).
pub fn basins(map: &Map, bounds: &Bounds, opts: &DistrictOptions) -> Result<Basins> {
    let (x0, y0) = (bounds.x0 - MARGIN, bounds.y0 - MARGIN);
    let w = bounds.x1 - bounds.x0 + 1 + 2 * MARGIN;
    let h = bounds.y1 - bounds.y0 + 1 + 2 * MARGIN;
    let (wu, hu) = (usize::try_from(w).map_err(|_| ViewError::Degenerate("empty box"))?, usize::try_from(h).map_err(|_| ViewError::Degenerate("empty box"))?);
    let mut counts: Vec<usize> = map.tiles.iter().map(|t| t.elements.len()).collect();
    counts.sort_unstable();
    let cap = if counts.is_empty() { 1 } else { counts[(counts.len() as f64 * 0.95) as usize] };
    let mut grid = vec![0.0f64; wu * hu];
    for tile in &map.tiles {
        let (x, y) = (tile.x, tile.y);
        if !(0 <= x - x0 && x - x0 < w && 0 <= y - y0 && y - y0 < h) {
            continue;
        }
        let ground = |x: i64, y: i64| map.ground(x, y).map(i64::from);
        let here = ground(x, y).unwrap_or(0);
        let jump = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .filter(|(dx, dy)| (0..GRID).contains(&(x + dx)) && (0..GRID).contains(&(y + dy)))
            .filter_map(|(dx, dy)| ground(x + dx, y + dy))
            .map(|g| (here - g).abs())
            .max()
            .unwrap_or(0);
        if jump <= opts.cliff {
            grid[((y - y0) * w + (x - x0)) as usize] = tile.elements.len().min(cap) as f64;
        }
    }
    let density = gaussian_blur(&grid, wu, hu, opts.smooth)?;
    let mut order: Vec<usize> = (0..wu * hu).collect();
    order.sort_by(|&a, &b| (-density[a]).partial_cmp(&-density[b]).unwrap_or(std::cmp::Ordering::Equal));
    let mut label: Vec<Option<usize>> = vec![None; wu * hu];
    let mut peaks: Vec<(usize, f64)> = Vec::new();
    let mut saddles: Vec<((usize, usize), f64)> = Vec::new();
    let mut saddle_at: HashMap<(usize, usize), usize> = HashMap::new();
    let top = density.iter().copied().reduce(f64::max).ok_or(ViewError::Degenerate("empty density map"))?;
    let floor = top * 0.02;
    for i in order {
        if density[i] <= floor {
            break;
        }
        let (x, y) = ((i % wu) as i64, (i / wu) as i64);
        let mut near = IntSet::default();
        for dx in -1..=1i64 {
            for dy in -1..=1i64 {
                if (dx != 0 || dy != 0) && 0 <= x + dx && x + dx < w && 0 <= y + dy && y + dy < h {
                    let j = ((y + dy) * w + (x + dx)) as usize;
                    if let Some(l) = label[j] {
                        near.add(l);
                    }
                }
            }
        }
        let members = near.members();
        if members.is_empty() {
            label[i] = Some(peaks.len());
            peaks.push((peaks.len(), density[i]));
        } else {
            // join the neighbouring basin with the highest peak; the tile is a saddle between every pair it touches
            let mut best = members[0];
            for &b in &members[1..] {
                if peaks[b].1 > peaks[best].1 {
                    best = b;
                }
            }
            label[i] = Some(best);
            for &a in &members {
                for &b in &members {
                    if a < b {
                        match saddle_at.get(&(a, b)) {
                            Some(&k) => saddles[k].1 = saddles[k].1.max(density[i]),
                            None => {
                                saddle_at.insert((a, b), saddles.len());
                                saddles.push(((a, b), 0.0f64.max(density[i])));
                            }
                        }
                    }
                }
            }
        }
    }
    let labels = label
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.map(|b| (((i % wu) as i64 + x0, (i / wu) as i64 + y0), b)))
        .collect();
    Ok(Basins { labels, peaks, saddles })
}

/// How many points each basin holds, and how many there are in all.
#[derive(Clone, Debug, Default)]
pub struct Sizes {
    pub total: i64,
    pub per_basin: HashMap<i64, i64>,
}

fn quotient(a: f64, b: f64) -> Result<f64> {
    if b == 0.0 {
        Err(ViewError::Degenerate("division by zero"))
    } else {
        Ok(a / b)
    }
}

/// Merges shallow dips: the pair of basins with the highest saddle share first, while any pair reaches
/// `district_persist`; a merge that would put more than `district_max` of the points into one basin is skipped
/// when both have `district_min` points of their own. Returns each basin's root basin.
pub fn merge_basins(peaks: &[(usize, f64)], saddles: &[((usize, usize), f64)], sizes: &Sizes, opts: &DistrictOptions) -> Result<Vec<(usize, usize)>> {
    let cap = opts.max * sizes.total as f64;
    let peak: HashMap<usize, f64> = peaks.iter().copied().collect();
    let mut parent: HashMap<usize, usize> = peaks.iter().map(|&(b, _)| (b, b)).collect();
    let mut count: HashMap<usize, i64> = peaks.iter().map(|&(b, _)| (b, sizes.per_basin.get(&(b as i64)).copied().unwrap_or(0))).collect();
    fn find(parent: &mut HashMap<usize, usize>, mut b: usize) -> Result<usize> {
        loop {
            let p = *parent.get(&b).ok_or(ViewError::Degenerate("unknown basin"))?;
            if p == b {
                return Ok(b);
            }
            let grand = *parent.get(&p).ok_or(ViewError::Degenerate("unknown basin"))?;
            parent.insert(b, grand);
            b = grand;
        }
    }
    loop {
        let mut merged: Vec<((usize, usize), f64)> = Vec::new();
        let mut at: HashMap<(usize, usize), usize> = HashMap::new();
        for &((a, b), s) in saddles {
            let (ra, rb) = (find(&mut parent, a)?, find(&mut parent, b)?);
            if ra == rb {
                continue;
            }
            let key = (ra.min(rb), ra.max(rb));
            match at.get(&key) {
                Some(&k) => merged[k].1 = merged[k].1.max(s),
                None => {
                    at.insert(key, merged.len());
                    merged.push((key, 0.0f64.max(s)));
                }
            }
        }
        let mut best: Option<(f64, usize, usize)> = None;
        for &((ra, rb), s) in &merged {
            let lower = peak.get(&ra).copied().zip(peak.get(&rb).copied()).map(|(a, b)| a.min(b)).ok_or(ViewError::Degenerate("unknown basin"))?;
            let share = quotient(s, lower)?;
            if share < opts.persist || best.is_some_and(|b| share <= b.0) {
                continue;
            }
            let (ca, cb) = (count[&ra], count[&rb]);
            if ca >= opts.min && cb >= opts.min && (ca + cb) as f64 > cap {
                continue;
            }
            best = Some((share, ra, rb));
        }
        let Some((_, ra, rb)) = best else { break };
        let (keep, gone) = if peak[&ra] >= peak[&rb] { (ra, rb) } else { (rb, ra) };
        parent.insert(gone, keep);
        let moved = count[&gone];
        *count.entry(keep).or_insert(0) += moved;
    }
    peaks.iter().map(|&(b, _)| Ok((b, find(&mut parent, b)?))).collect()
}

/// A district's root basin and the points in it.
type Group = (i64, Vec<usize>);

/// The result of grouping points into districts.
#[derive(Debug)]
pub struct Districts {
    /// Point indices per district, the district with the largest total score first.
    pub groups: Vec<Vec<usize>>,
    /// Each tile's district, in the density map's order.
    pub tiles: Vec<((i64, i64), usize)>,
    /// How many basins there were before merging.
    pub basins: usize,
}

/// Groups the points by the basin of their tile, merging basins and joining small districts.
pub fn districts_of(points: &[Point], map: &Map, bounds: &Bounds, opts: &DistrictOptions) -> Result<Districts> {
    let found = basins(map, bounds, opts)?;
    let label_at: HashMap<(i64, i64), usize> = found.labels.iter().copied().collect();
    let mut basin_of: Vec<i64> = Vec::with_capacity(points.len());
    for p in points {
        let b = match label_at.get(&(p.x, p.y)) {
            Some(&b) => b as i64,
            None => {
                // off the density map: the nearest labelled tile, the first of equals
                let mut near: Option<(i64, usize)> = None;
                for &(t, b) in &found.labels {
                    let d = (t.0 - p.x).pow(2) + (t.1 - p.y).pow(2);
                    if near.is_none_or(|(best, _)| d < best) {
                        near = Some((d, b));
                    }
                }
                near.map_or(-1, |(_, b)| b as i64)
            }
        };
        basin_of.push(b);
    }
    let mut sizes = Sizes { total: points.len() as i64, per_basin: HashMap::new() };
    for &b in &basin_of {
        *sizes.per_basin.entry(b).or_insert(0) += 1;
    }
    let mut merged: HashMap<i64, i64> = merge_basins(&found.peaks, &found.saddles, &sizes, opts)?.into_iter().map(|(b, r)| (b as i64, r as i64)).collect();
    let raw = found.peaks.len();
    let find = |merged: &HashMap<i64, i64>, mut b: i64| {
        while let Some(&next) = merged.get(&b) {
            if next == b {
                break;
            }
            b = next;
        }
        b
    };
    let connection = |merged: &HashMap<i64, i64>, a: i64, b: i64| {
        found
            .saddles
            .iter()
            .filter(|&&((x, y), _)| {
                let (fx, fy) = (find(merged, x as i64), find(merged, y as i64));
                (fx == a && fy == b) || (fx == b && fy == a)
            })
            .map(|&(_, s)| s)
            .reduce(f64::max)
            .unwrap_or(0.0)
    };
    let cap = opts.max * points.len() as f64;
    let group_points = |merged: &HashMap<i64, i64>| {
        let mut groups: Vec<Group> = Vec::new();
        for (i, &b) in basin_of.iter().enumerate() {
            let root = find(merged, b);
            match groups.iter_mut().find(|g| g.0 == root) {
                Some(g) => g.1.push(i),
                None => groups.push((root, vec![i])),
            }
        }
        groups
    };
    // small districts join the neighbour they are best connected to
    loop {
        let groups = group_points(&merged);
        let mut small: Option<&Group> = None;
        for g in groups.iter().filter(|g| (g.1.len() as i64) < opts.min && g.0 >= 0) {
            if small.is_none_or(|s| g.1.len() < s.1.len()) {
                small = Some(g);
            }
        }
        let Some(small) = small else { break };
        let b = small.0;
        let others: Vec<&Group> = groups.iter().filter(|g| g.0 != b && g.0 >= 0).collect();
        if others.is_empty() {
            break;
        }
        let mut target: Option<(&Group, (bool, f64, usize))> = None;
        for o in &others {
            let key = ((o.1.len() + small.1.len()) as f64 <= cap, connection(&merged, b, o.0), o.1.len());
            let better = match &target {
                None => true,
                Some((_, k)) => key.partial_cmp(k) == Some(std::cmp::Ordering::Greater),
            };
            if better {
                target = Some((o, key));
            }
        }
        let mut target = target.map(|(o, _)| o.0).ok_or(ViewError::Degenerate("no district to join"))?;
        if connection(&merged, b, target) <= 0.0 {
            // not adjacent to any district with points: the nearest by distance
            let mut best: Option<(f64, i64)> = None;
            for o in &others {
                let d = small
                    .1
                    .iter()
                    .flat_map(|&i| o.1.iter().map(move |&j| distance(&points[i], &points[j])))
                    .reduce(f64::min)
                    .ok_or(ViewError::Degenerate("empty district"))?;
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, o.0));
                }
            }
            target = best.map(|(_, o)| o).ok_or(ViewError::Degenerate("no district to join"))?;
        }
        merged.insert(b, target);
    }
    let groups = group_points(&merged);
    let score_of = |g: &Group| -g.1.iter().map(|&i| points[i].score).exact_sum();
    let mut order: Vec<&Group> = groups.iter().collect();
    order.sort_by(|a, b| score_of(a).partial_cmp(&score_of(b)).unwrap_or(std::cmp::Ordering::Equal));
    let index: HashMap<i64, usize> = order.iter().enumerate().map(|(k, g)| (g.0, k)).collect();
    let tiles = found
        .labels
        .iter()
        .filter_map(|&(t, b)| index.get(&find(&merged, b as i64)).map(|&k| (t, k)))
        .collect();
    Ok(Districts { groups: order.iter().map(|g| g.1.clone()).collect(), tiles, basins: raw })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_the_mass_away_from_the_edges() {
        let mut grid = vec![0.0; 15 * 15];
        grid[7 * 15 + 7] = 1.0;
        let blurred = gaussian_blur(&grid, 15, 15, 1.0).unwrap();
        let total: f64 = blurred.iter().sum();
        assert!((total - 1.0).abs() < 1e-9);
        assert!(blurred[7 * 15 + 7] > blurred[7 * 15 + 8]);
    }

    #[test]
    fn a_short_grid_is_an_error() {
        assert!(gaussian_blur(&[0.0; 3], 2, 2, 1.0).is_err());
    }

    #[test]
    fn shallow_dips_merge() {
        let peaks = [(0, 10.0), (1, 8.0)];
        let saddles = [((0, 1), 7.5)];
        let sizes = Sizes { total: 0, per_basin: HashMap::new() };
        let merged = merge_basins(&peaks, &saddles, &sizes, &DistrictOptions::default()).unwrap();
        assert_eq!(merged, vec![(0, 0), (1, 0)]);
    }
}
