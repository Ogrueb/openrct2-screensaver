//! The park's route: what a pan costs, how the close-ups are ordered into a closed circuit, where companion
//! views join it, and how the finished route is judged.

use std::f64::consts::PI;

use serde::Serialize;
use serde_json::Value;

use crate::error::{Result, RouteError};
use crate::num::{div, exact_sum, float_mod, hypot, pow2, round_int, round_to};
use crate::opts::Opts;
use crate::view::View;

const HEIGHT_PER_TILE: f64 = 16.0;

/// A pan's cost in the circuit, seconds: its moving time (screen distance at the wider of its two zooms,
/// over `route_speed` of the speed tolerance there) plus `route_change` for an angle change and per zoom level
/// changed, and one more when it does both.
pub fn route_cost(a: &View, b: &View, opts: &Opts) -> Result<f64> {
    let zoom = a.zoom_level()?.max(b.zoom_level()?);
    let rotation = a.rotation()?;
    let sa = tile_corner(a, rotation);
    let sb = tile_corner(b, rotation);
    let px = hypot(sb.0 - sa.0, sb.1 - sa.1) / pow2(zoom);
    let tolerance = opts.threshold_or_tolerance(zoom);
    let turns = rotation != b.rotation()?;
    let zooms = (a.zoom_level()? - b.zoom_level()?).abs();
    let changes = i64::from(turns) + zooms + if turns { zooms } else { 0 };
    Ok(div(px, opts.route_speed * tolerance)? + opts.route_change * changes as f64)
}

/// The tile corner (not centre) of a view on screen.
fn tile_corner(v: &View, rotation: i64) -> (f64, f64) {
    crate::geometry::screen_point((v.x * 32) as f64, (v.y * 32) as f64, v.z as f64, rotation)
}

/// Makes each view on a continuous companion animation (one without a cue) an ordinary stop of the park's
/// route: inserted where it adds the least `route_cost` between two neighbouring views, the return to the
/// first view included but never inside a ride pair, and flagged `fixed`.
pub fn route_stops(views: &mut [View], opts: &Opts) -> Result<Vec<View>> {
    let stops: Vec<usize> = (0..views.len())
        .filter(|&i| views[i].animation.is_some() && views[i].cue.is_none() && views[i].show.is_none())
        .collect();
    let mut route: Vec<usize> =
        (0..views.len()).filter(|&i| views[i].animation.is_none() && views[i].show.is_none()).collect();
    if stops.is_empty() || route.is_empty() {
        for v in views.iter_mut() {
            v.extra.shift_remove("_leg");
        }
        return Ok(views.to_vec());
    }
    for stop in stops {
        let leg_of = |i: usize| views[i].extra.get("_leg").filter(|l| !l.is_null());
        let allowed: Vec<usize> = (1..=route.len())
            .filter(|&i| !(i < route.len() && leg_of(route[i - 1]).is_some() && leg_of(route[i - 1]) == leg_of(route[i])))
            .collect();
        let mut best: Option<(f64, usize)> = None;
        for i in allowed {
            let (a, b) = (route[i - 1], route[i % route.len()]);
            let direct = if route.len() > 1 { route_cost(&views[a], &views[b], opts)? } else { 0.0 };
            let added = route_cost(&views[a], &views[stop], opts)? + route_cost(&views[stop], &views[b], opts)? - direct;
            if best.is_none_or(|(c, j)| (added, i) < (c, j)) {
                best = Some((added, i));
            }
        }
        let (_, at) = best.ok_or_else(|| RouteError::value("min() arg is an empty sequence"))?;
        views[stop].fixed = Some(true);
        if opts.pan > 0.0 && views[stop].pan.is_none() {
            views[stop].pan = Some(opts.pan);
        }
        route.insert(at, stop);
    }
    for &i in &route {
        views[i].extra.shift_remove("_leg");
    }
    let mut out: Vec<View> = route.iter().map(|&i| views[i].clone()).collect();
    out.extend(views.iter().filter(|v| !v.in_route()).cloned());
    Ok(out)
}

/// The close-ups as legs of a route: a ride pair is one leg, always in its own order; every other view is a
/// leg of its own. Indices into `close`.
pub fn route_legs(close: &[View]) -> Vec<Vec<usize>> {
    let mut legs = Vec::new();
    let mut seen = vec![false; close.len()];
    for (i, v) in close.iter().enumerate() {
        if seen[i] {
            continue;
        }
        if let Some(ride) = v.ride {
            let other = (0..close.len()).find(|&j| j != i && close[j].ride == Some(ride) && !seen[j]);
            if let Some(j) = other {
                legs.push(vec![i, j]);
                seen[i] = true;
                seen[j] = true;
                continue;
            }
        }
        legs.push(vec![i]);
        seen[i] = true;
    }
    legs
}

fn radians(degrees: f64) -> f64 {
    degrees * (PI / 180.0)
}

/// The angle between two headings, 0 to pi.
fn turn_between(from: f64, to: f64) -> f64 {
    (float_mod(to - from + PI, 2.0 * PI) - PI).abs()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bend {
    Straight,
    Curve,
    Reverse,
}

fn bend_of(d: f64) -> Bend {
    if d < radians(30.0) {
        Bend::Straight
    } else if d > radians(150.0) {
        Bend::Reverse
    } else {
        Bend::Curve
    }
}

/// Spearman-style rank correlation of a visit order with a position (`m` values).
fn rank_correlation(values: &[f64]) -> Result<f64> {
    let m = values.len();
    let mut by_value: Vec<usize> = (0..m).collect();
    by_value.sort_by(|&p, &q| values[p].partial_cmp(&values[q]).unwrap_or(std::cmp::Ordering::Equal));
    let mut ranks = vec![0usize; m];
    for (rank, &i) in by_value.iter().enumerate() {
        ranks[i] = rank;
    }
    let squares: i64 = (0..m).map(|i| (i as i64 - ranks[i] as i64).pow(2)).sum();
    let mm = m as i64;
    div(6.0 * squares as f64, (mm * (mm * mm - 1)) as f64).map(|r| 1.0 - r)
}

struct Circuit<'a> {
    pts: Vec<[f64; 3]>,
    costs: Vec<Vec<f64>>,
    headings: Vec<Vec<f64>>,
    moves: Vec<Vec<bool>>,
    district: &'a [Option<i64>],
    district_cost: f64,
}

impl Circuit<'_> {
    fn shape(&self, order: &[usize]) -> Result<f64> {
        let n = self.pts.len();
        let closed: Vec<(usize, usize)> = (0..order.len()).map(|k| (order[k], order[(k + 1) % order.len()])).collect();
        let real: Vec<(usize, usize)> = closed.iter().copied().filter(|&(i, j)| self.moves[i][j]).collect();
        let mut penalty = 0.0;
        let mut kinds = Vec::new();
        for k in 0..real.len() {
            let ((i, j), (p, q)) = (real[k], real[(k + 1) % real.len()]);
            let d = turn_between(self.headings[i][j], self.headings[p][q]);
            kinds.push(bend_of(d));
            if radians(45.0) <= d && d <= radians(135.0) {
                penalty -= 1.0;
            }
        }
        let mut run = 1;
        for kind in &kinds {
            run = if *kind == Bend::Straight { run + 1 } else { 1 };
            if run >= 3 {
                penalty += 4.0;
            }
        }
        let doubles = (0..kinds.len()).filter(|&k| kinds[k] == Bend::Reverse && kinds[(k + 1) % kinds.len()] == Bend::Reverse).count();
        penalty += 6.0 * doubles as f64;
        for (a, &(i, j)) in real.iter().enumerate() {
            for &(k, l) in &real[a + 1..] {
                let d = turn_between(self.headings[i][j], self.headings[k][l]);
                if d > radians(150.0) {
                    let mi = ((self.pts[i][0] + self.pts[j][0]) / 2.0, (self.pts[i][1] + self.pts[j][1]) / 2.0);
                    let mk = ((self.pts[k][0] + self.pts[l][0]) / 2.0, (self.pts[k][1] + self.pts[l][1]) / 2.0);
                    if hypot(mi.0 - mk.0, mi.1 - mk.1) < 8.0 {
                        penalty += 4.0;
                    }
                }
            }
        }
        if n >= 4 {
            let xs: Vec<f64> = order.iter().map(|&i| self.pts[i][0]).collect();
            let ys: Vec<f64> = order.iter().map(|&i| self.pts[i][1]).collect();
            let sweep = rank_correlation(&xs)?.abs().max(rank_correlation(&ys)?.abs());
            if sweep > 0.5 {
                penalty += 20.0 * (sweep - 0.5);
            }
        }
        if self.district_cost != 0.0 {
            let runs = closed.iter().filter(|&&(i, j)| self.district[i] != self.district[j]).count() as i64;
            let mut kinds_of_district: Vec<Option<i64>> = self.district.to_vec();
            kinds_of_district.sort_unstable();
            kinds_of_district.dedup();
            penalty += self.district_cost * (runs - kinds_of_district.len() as i64).max(0) as f64;
        }
        Ok(penalty)
    }

    fn cost(&self, order: &[usize]) -> Result<f64> {
        let travel = exact_sum((0..order.len()).map(|k| self.costs[order[k]][order[(k + 1) % order.len()]]));
        Ok(travel + self.shape(order)?)
    }
}

/// The overview, the close-ups in `order` (indices into `close`), then the rest.
fn arrange(views: &[View], first: &[usize], close: &[usize], rest: &[usize], order: &[usize]) -> Vec<View> {
    let at = first.iter().copied().chain(order.iter().map(|&k| close[k])).chain(rest.iter().copied());
    at.map(|i| views[i].clone()).collect()
}

/// The next permutation in lexicographic order, as `itertools.permutations` walks them.
pub fn next_permutation(items: &mut [usize]) -> bool {
    let n = items.len();
    if n < 2 {
        return false;
    }
    let mut i = n - 1;
    while i > 0 && items[i - 1] >= items[i] {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    let mut j = n - 1;
    while items[j] <= items[i - 1] {
        j -= 1;
    }
    items.swap(i - 1, j);
    items[i..].reverse();
    true
}

/// The generated views reordered into a closed circuit: the overview stays first, the close-up nearest its
/// centre comes next, and the other close-ups follow in the order with the lowest cost over the closed loop,
/// searched exhaustively. A pan's cost is its moving time plus `route_change`; the loop's shape adds penalties
/// for what reads as a sweep rather than a tour. Companion views stay where they are, at the end.
pub fn circuit_order(views: &mut [View], opts: &Opts) -> Result<Vec<View>> {
    let first: Vec<usize> = (0..views.len()).filter(|&i| views[i].is_overview()).take(1).collect();
    let close: Vec<usize> = (0..views.len()).filter(|&i| views[i].is_close()).collect();
    let rest: Vec<usize> = (0..views.len())
        .filter(|&i| !first.iter().any(|&f| views[f] == views[i]) && !close.iter().any(|&c| views[c] == views[i]))
        .collect();
    if close.len() < 3 {
        return Ok(views.to_vec());
    }
    let close_views: Vec<View> = close.iter().map(|&i| views[i].clone()).collect();
    let legs = route_legs(&close_views);
    let n = close.len();
    let pts: Vec<[f64; 3]> = close_views.iter().map(|v| [v.x as f64, v.y as f64, v.z as f64 / HEIGHT_PER_TILE]).collect();
    let district: Vec<Option<i64>> = close_views.iter().map(View::district).collect();
    let district_cost = if district.iter().all(Option::is_some) { opts.route_district } else { 0.0 };
    let mut costs = vec![vec![0.0; n]; n];
    let mut headings = vec![vec![0.0; n]; n];
    let mut moves = vec![vec![false; n]; n];
    for i in 0..n {
        for j in 0..n {
            if i != j {
                costs[i][j] = route_cost(&close_views[i], &close_views[j], opts)?;
                headings[i][j] = (pts[j][1] - pts[i][1]).atan2(pts[j][0] - pts[i][0]);
                moves[i][j] = hypot(pts[j][0] - pts[i][0], pts[j][1] - pts[i][1]) > 0.5;
            }
        }
    }
    let circuit = Circuit { pts, costs, headings, moves, district: &district, district_cost };
    let (cx, cy) = match first.first() {
        Some(&f) => (views[f].x as f64, views[f].y as f64),
        None => {
            let sum = |k: usize| circuit.pts.iter().map(|p| p[k] as i64).sum::<i64>() as f64;
            (sum(0) / n as f64, sum(1) / n as f64)
        }
    };
    let mut nearest = 0;
    let mut nearest_key = f64::INFINITY;
    for (i, p) in circuit.pts.iter().enumerate() {
        let d = hypot(p[0] - cx, p[1] - cy);
        if d < nearest_key {
            nearest_key = d;
            nearest = i;
        }
    }
    let start = legs
        .iter()
        .find(|leg| leg.contains(&nearest))
        .cloned()
        .ok_or_else(|| RouteError::value("no leg holds the nearest view"))?;
    let others: Vec<&Vec<usize>> = legs.iter().filter(|&leg| *leg != start).collect();
    let wanted = opts.circuit_variants.max(1) as usize;
    let margin = opts.variant_margin;
    let mut best: Option<(f64, Vec<usize>)> = None;
    let mut near: Vec<(f64, Vec<usize>)> = Vec::new();
    let mut perm: Vec<usize> = (0..others.len()).collect();
    loop {
        let order: Vec<usize> =
            start.iter().copied().chain(perm.iter().flat_map(|&k| others[k].iter().copied())).collect();
        let skip = order.len() > 1 && order[1] > order[order.len() - 1] && order.len() == legs.len();
        if !skip {
            let c = circuit.cost(&order)?;
            if best.as_ref().is_none_or(|(b, _)| c < b - 1e-9) {
                near.retain(|(c2, _)| *c2 <= c * (1.0 + margin));
                best = Some((c, order.clone()));
            }
            if wanted > 1 {
                if let Some((b, _)) = &best {
                    if c <= b * (1.0 + margin) {
                        near.push((c, order));
                    }
                }
            }
        }
        if !next_permutation(&mut perm) {
            break;
        }
    }
    let (_, best_order) = best.ok_or_else(|| RouteError::value("no circuit"))?;
    let mut orders = vec![best_order];
    near.sort_by(|p, q| p.0.partial_cmp(&q.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| p.1.cmp(&q.1)));
    for (_, order) in near {
        if orders.len() >= wanted {
            break;
        }
        if !orders.contains(&order) {
            orders.push(order);
        }
    }
    if opts.circuit_reverse && legs.iter().all(|leg| leg.len() == 1) {
        let reversed: Vec<Vec<usize>> = orders.iter().map(|o| std::iter::once(o[0]).chain(o[1..].iter().rev().copied()).collect()).collect();
        orders.extend(reversed);
        let flags: Vec<Value> = (1..orders.len()).map(|i| Value::Bool(i >= orders.len() / 2)).collect();
        if let Some(head) = views.first_mut() {
            head.extra.insert("_reversed".into(), Value::Array(flags));
        }
    }
    if orders.len() > 1 {
        let variants: Vec<Value> = orders[1..]
            .iter()
            .map(|o| Value::Array(arrange(views, &first, &close, &rest, o).iter().map(View::to_json).collect()))
            .collect();
        if let Some(head) = views.first_mut() {
            let list = head.extra.entry("_variants").or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(items) = list {
                items.extend(variants);
            }
        }
    }
    Ok(arrange(views, &first, &close, &rest, &orders[0]))
}

/// How a park's views are laid out as a route.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RouteMetrics {
    pub length: i64,
    pub shortest: i64,
    pub turns: usize,
    pub zooms: usize,
    #[serde(rename = "zoomSteps")]
    pub zoom_steps: i64,
    pub headings: Headings,
    #[serde(rename = "straightRuns")]
    pub straight_runs: usize,
    #[serde(rename = "doubleReversals")]
    pub double_reversals: usize,
    pub sweep: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Headings {
    pub straight: usize,
    pub bend: usize,
    pub reverse: usize,
}

/// The route's length, shortest alternative, turns, zoom changes, bends, runs and sweep; `None` under two
/// close-ups.
pub fn route_metrics(views: &[View]) -> Result<Option<RouteMetrics>> {
    let close: Vec<&View> = views.iter().filter(|v| !v.is_overview() && !v.has_show() && !v.is_cut()).collect();
    if close.len() < 2 {
        return Ok(None);
    }
    let pts: Vec<[f64; 3]> = close.iter().map(|v| [v.x as f64, v.y as f64, v.z as f64 / HEIGHT_PER_TILE]).collect();
    let dist = |a: &[f64; 3], b: &[f64; 3]| hypot(a[0] - b[0], a[1] - b[1]);
    let loop_length = |order: &[usize]| exact_sum((0..order.len()).map(|k| dist(&pts[order[k]], &pts[order[(k + 1) % order.len()]])));
    let order: Vec<usize> = (0..pts.len()).collect();
    let length = loop_length(&order);
    let mut shortest = length;
    if pts.len() <= 9 {
        let mut rest: Vec<usize> = (1..pts.len()).collect();
        let mut best = f64::INFINITY;
        loop {
            let candidate: Vec<usize> = std::iter::once(0).chain(rest.iter().copied()).collect();
            best = best.min(loop_length(&candidate));
            if !next_permutation(&mut rest) {
                break;
            }
        }
        shortest = best;
    }
    let (mut turns, mut zooms, mut zoom_steps) = (0, 0, 0);
    for k in 0..close.len() {
        let (a, b) = (close[k], close[(k + 1) % close.len()]);
        if a.rotation()? != b.rotation()? {
            turns += 1;
        }
        if a.zoom_level()? != b.zoom_level()? {
            zooms += 1;
        }
        zoom_steps += (a.zoom_level()? - b.zoom_level()?).abs();
    }
    let mut headings = Vec::new();
    for i in 0..pts.len() {
        let (a, b) = (&pts[i], &pts[(i + 1) % pts.len()]);
        if dist(a, b) > 0.5 {
            headings.push((b[1] - a[1]).atan2(b[0] - a[0]));
        }
    }
    let mut bends = Headings { straight: 0, bend: 0, reverse: 0 };
    let mut kinds = Vec::new();
    for k in 0..headings.len() {
        let kind = bend_of(turn_between(headings[k], headings[(k + 1) % headings.len()]));
        match kind {
            Bend::Straight => bends.straight += 1,
            Bend::Curve => bends.bend += 1,
            Bend::Reverse => bends.reverse += 1,
        }
        kinds.push(kind);
    }
    let (mut runs, mut run) = (0, 1);
    for kind in &kinds {
        run = if *kind == Bend::Straight { run + 1 } else { 1 };
        if run == 3 {
            runs += 1;
        }
    }
    let doubles = kinds.windows(2).filter(|w| w[0] == Bend::Reverse && w[1] == Bend::Reverse).count();
    let correlation = |values: Vec<f64>| -> Result<f64> {
        if values.len() < 3 {
            Ok(0.0)
        } else {
            rank_correlation(&values)
        }
    };
    let sweep = if pts.len() >= 4 && length >= 1.0 {
        let xs = correlation(pts.iter().map(|p| p[0]).collect())?.abs();
        let ys = correlation(pts.iter().map(|p| p[1]).collect())?.abs();
        xs.max(ys)
    } else {
        0.0
    };
    Ok(Some(RouteMetrics {
        length: round_int(length)?,
        shortest: round_int(shortest)?,
        turns,
        zooms,
        zoom_steps,
        headings: bends,
        straight_runs: runs,
        double_reversals: doubles,
        sweep: round_to(sweep, 2),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permutations_come_in_lexicographic_order() {
        let mut items = vec![0, 1, 2];
        let mut seen = vec![items.clone()];
        while next_permutation(&mut items) {
            seen.push(items.clone());
        }
        assert_eq!(seen.len(), 6);
        assert_eq!(seen[1], vec![0, 2, 1]);
        assert_eq!(seen[5], vec![2, 1, 0]);
    }
}
