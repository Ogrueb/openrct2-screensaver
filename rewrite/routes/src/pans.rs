//! How the plugin plays a pan: its zoom and speed, the stretch of too-fast pans, and the timing of a park.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{Result, RouteError};
use crate::geometry::tile_centre;
use crate::num::{div, exact_sum, hypot, modulo, pow2, dist3, round_int, round_to};
use crate::opts::Opts;
use crate::view::{coordinate_value, View};

/// The zoom a pan runs at, its average screen speed there and the tolerance at that zoom.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PanPlan {
    pub zoom: i64,
    pub speed: f64,
    pub tolerance: f64,
}

/// The zoom a pan from view `a` to view `b` runs at and its average screen speed there, as the plugin
/// plays it. `None` when the plugin cuts instead.
pub fn plan_pan(a: &View, b: &View, move_ms: f64, opts: &Opts, returning: bool) -> Result<Option<PanPlan>> {
    let pa = [a.x * 32.0 + 16.0, a.y * 32.0 + 16.0, a.z as f64];
    let pb = [b.x * 32.0 + 16.0, b.y * 32.0 + 16.0, b.z as f64];
    if move_ms < 500.0 || dist3(pa, pb) < 16.0 {
        return Ok(None);
    }
    let start = a.pan_changes.as_deref().unwrap_or("end") == "start";
    let (ra, rb) = (a.rotation()?, b.rotation()?);
    let turn = modulo(rb - ra, 4);
    let first = if turn == 2 {
        1
    } else if start {
        if turn == 3 {
            -1
        } else {
            turn
        }
    } else {
        0
    };
    let rotation = modulo(ra + first, 4);
    let dz = b.zoom_level()? - a.zoom_level()?;
    let half = dz / 2; // int(dz / 2) truncates toward zero, as integer division does in Rust
    let zoom = a.zoom_level()?
        + if dz.abs() <= 1 {
            if start {
                dz
            } else {
                0
            }
        } else if start {
            dz - half
        } else {
            half
        };
    let (sa, sb) = (tile_centre(a.x, a.y, pa[2], rotation), tile_centre(b.x, b.y, pb[2], rotation));
    let distance = hypot(sb.0 - sa.0, sb.1 - sa.1);
    let threshold = a.zoom_threshold.filter(|t| *t != 0.0);
    let tolerance = |z: i64| threshold.unwrap_or_else(|| opts.tolerance(z));
    if returning && b.zoom_level()? > a.zoom_level()? {
        let (sa, sb) = (tile_centre(a.x, a.y, pa[2], ra), tile_centre(b.x, b.y, pb[2], ra));
        let levels = a.zoom_level()? + 1..=b.zoom_level()?;
        let count = (b.zoom_level()? - a.zoom_level()?) as f64;
        let total: f64 = levels.map(pow2).sum();
        let speed = div(hypot(sb.0 - sa.0, sb.1 - sa.1), total * move_ms / count)? * 1000.0;
        return Ok(Some(PanPlan { zoom: b.zoom_level()?, speed, tolerance: tolerance(b.zoom_level()?) }));
    }
    let speed = |z: i64| distance / pow2(z) * 1000.0 / move_ms;
    let widest = if dz == 0 { 3.min(a.zoom_level()? + 1) } else { a.zoom_level()?.max(b.zoom_level()?) };
    let mut zoom = zoom;
    while zoom < widest && speed(zoom) > tolerance(zoom) {
        zoom += 1;
    }
    Ok(Some(PanPlan { zoom, speed: speed(zoom), tolerance: tolerance(zoom) }))
}

/// A pan: the view it starts at, the view it goes to (indices into the list asked about) and whether it
/// is the park's return pan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub from: usize,
    pub to: usize,
    pub returning: bool,
}

/// Pans among the views at `order` (indices into `views`): each to the next, the last back to the first
/// (zooming out as it goes), cut-in views left out.
pub fn pan_pairs_of(views: &[View], order: &[usize]) -> Vec<Pair> {
    let kept: Vec<usize> = order.iter().copied().filter(|&i| !views[i].is_cut()).collect();
    let mut pairs: Vec<Pair> = kept.windows(2).map(|w| Pair { from: w[0], to: w[1], returning: false }).collect();
    if let (Some(&first), Some(&last)) = (kept.first(), kept.last()) {
        if kept.len() > 1 && !views[first].has_show() {
            pairs.push(Pair { from: last, to: first, returning: true });
        }
    }
    pairs
}

pub fn pan_pairs(views: &[View]) -> Vec<Pair> {
    let order: Vec<usize> = (0..views.len()).collect();
    pan_pairs_of(views, &order)
}

/// Gives a generated pan that is too fast for the tolerance at its zoom more moving time, in 100 ms steps,
/// until it is not. Overviews are left alone. Returns the number of pans stretched and the seconds added.
pub fn stretch_pans(views: &mut [View], opts: &Opts) -> Result<(usize, f64)> {
    let (mut stretched, mut added) = (0usize, 0.0);
    for pair in pan_pairs(views) {
        let a = &views[pair.from];
        let pan = a.pan_share();
        if pan == 0.0 || a.has_show() || a.is_overview() || a.has_cue() {
            continue;
        }
        let move_ms = pan * a.hold_time()? * 1000.0;
        let planned = plan_pan(a, &views[pair.to], move_ms, opts, pair.returning)?;
        if planned.is_none_or(|p| p.speed <= p.tolerance) {
            continue;
        }
        let still = a.hold_time()? - move_ms / 1000.0;
        let mut move_ms = (move_ms / 100.0).ceil() * 100.0;
        let mut guard = 0u32;
        loop {
            let plan = plan_pan(&views[pair.from], &views[pair.to], move_ms, opts, pair.returning)?
                .ok_or_else(|| RouteError::value("the pan became a cut"))?;
            if plan.speed <= plan.tolerance {
                break;
            }
            guard += 1;
            if guard > 5_000_000 {
                return Err(RouteError::value("a pan cannot be stretched to its tolerance"));
            }
            move_ms += 100.0;
        }
        let hold = round_to(still + move_ms / 1000.0, 3);
        let a = &mut views[pair.from];
        added += hold - a.hold_time()?;
        a.hold = Some(hold);
        a.pan = Some(round_to(move_ms / 1000.0 / hold, 4));
        stretched += 1;
    }
    Ok((stretched, added))
}

/// One pan's run zoom and average screen speed against the tolerance there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanSpeed {
    pub from: usize,
    pub to: usize,
    pub zoom: i64,
    pub speed: i64,
    pub tolerance: i64,
    pub over: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<bool>,
}

pub fn pan_speeds(views: &[View], opts: &Opts) -> Result<Vec<PanSpeed>> {
    let mut out = Vec::new();
    for (i, pair) in pan_pairs(views).into_iter().enumerate() {
        let a = &views[pair.from];
        let pan = a.pan_share();
        if pan == 0.0 || a.has_show() {
            continue;
        }
        let Some(plan) = plan_pan(a, &views[pair.to], pan * a.hold_time()? * 1000.0, opts, pair.returning)? else {
            continue;
        };
        out.push(PanSpeed {
            from: i + 1,
            to: (i + 1) % views.len() + 1,
            zoom: plan.zoom,
            speed: round_int(plan.speed)?,
            tolerance: round_int(plan.tolerance)?,
            over: plan.speed > plan.tolerance,
            overview: a.is_overview().then_some(true),
        });
    }
    Ok(out)
}

struct Timed {
    index: usize,
    still: f64,
    moving: Option<f64>,
}

/// Each view's still time and the moving time of its pan, at the zoom the pan runs at.
fn timed(views: &[View], order: &[usize], still: &[f64], opts: &Opts) -> Result<(Vec<Timed>, f64)> {
    let probe = 1e7; // ms: long enough for the planner to keep the pan at its base zoom
    let mut out = Vec::new();
    let mut moving = 0.0;
    for pair in pan_pairs_of(views, order) {
        let a = pair.from;
        if views[a].is_overview() || !views[a].in_route() {
            out.push(Timed { index: a, still: still[a], moving: None });
            continue;
        }
        match plan_pan(&views[a], &views[pair.to], probe, opts, pair.returning)? {
            None => out.push(Timed { index: a, still: still[a], moving: Some(0.0) }),
            Some(plan) => {
                let travel = div(plan.speed * probe / 1000.0, opts.route_speed * plan.tolerance)?;
                let travel = opts.move_min.max(travel);
                moving += travel;
                out.push(Timed { index: a, still: still[a], moving: Some(travel) });
            }
        }
    }
    let last = *order.last().ok_or_else(|| RouteError::value("list index out of range"))?;
    if !out.iter().any(|t| t.index == last) {
        out.push(Timed { index: last, still: still[last], moving: None });
    }
    Ok((out, moving))
}

/// Timing from pan length: each generated view's hold becomes its still time plus the moving time of its pan
/// to the next view, at least `move_min`. The park's time grows with the moving time up to `park_cap`; over it
/// beads go first (lowest spot score), then the lowest-scoring close-ups. Returns the views left, in order.
pub fn pan_timing(views: &mut [View], opts: &Opts) -> Result<Vec<View>> {
    if !opts.pan_timing || opts.pan <= 0.0 || views.len() < 2 {
        return Ok(views.to_vec());
    }
    let cap = div(opts.park_cap, opts.time_scale)?;
    let (minimum, base) = (opts.view_time, opts.base_views);
    let mut still: Vec<f64> = views
        .iter()
        .map(|v| if v.is_bead() { Ok(opts.bead_still) } else { v.hold_time() })
        .collect::<Result<_>>()?;
    let mut alive: Vec<usize> = (0..views.len()).collect();
    let mut dropped = Vec::new();
    loop {
        let route: Vec<usize> = alive.iter().copied().filter(|&i| views[i].animation.is_none()).collect();
        let (plan, _) = timed(views, &route, &still, opts)?;
        let total = exact_sum(plan.iter().filter(|t| views[t.index].in_route()).map(|t| t.still + t.moving.unwrap_or(0.0)));
        if total <= cap {
            break;
        }
        let beads: Vec<usize> = alive.iter().copied().filter(|&i| views[i].is_bead()).collect();
        let candidates: Vec<usize> = if beads.is_empty() {
            alive
                .iter()
                .copied()
                .skip(2)
                .filter(|&i| {
                    let v = &views[i];
                    !(v.is_overview() || v.is_fixed() || v.animation.is_some() || v.show.is_some())
                })
                .collect()
        } else {
            beads
        };
        if candidates.is_empty() {
            break;
        }
        let mut victim: Option<(usize, f64)> = None;
        for &i in &candidates {
            let key = if views[i].is_bead() { spot_score(&views[i])? } else { still[i] };
            if victim.is_none_or(|(_, best)| key < best) {
                victim = Some((i, key));
            }
        }
        let Some((victim, _)) = victim else { break };
        dropped.push(json!({"x": coordinate_value(views[victim].x), "y": coordinate_value(views[victim].y), "bead": views[victim].is_bead()}));
        alive.retain(|&i| i != victim);
        if !views[victim].is_bead() {
            let unpinned: Vec<usize> = alive
                .iter()
                .copied()
                .filter(|&i| !views[i].is_bead() && views[i].animation.is_none() && views[i].show.is_none())
                .collect();
            let before = exact_sum(unpinned.iter().map(|&i| still[i])) + still[victim];
            let n = unpinned.len() as i64;
            let after = (opts.park_time + ((n - base).max(0) as f64) * minimum).max(n as f64 * minimum);
            if before > 0.0 && after < before {
                for &i in &unpinned {
                    still[i] = round_to(still[i] * after / before, 2);
                }
            }
        }
    }
    let (plan, moving) = timed(views, &alive, &still, opts)?;
    for t in &plan {
        let Some(travel) = t.moving else { continue };
        let v = &mut views[t.index];
        v.hold = Some(round_to(t.still + travel, 2));
        if travel != 0.0 {
            v.pan = Some(round_to(div(travel, v.hold_time()?)?, 4));
        } else {
            v.pan = None;
        }
        v.why_mut().insert("timing".into(), json!({"still": round_to(t.still, 2), "move": round_to(travel, 2)}));
    }
    let still_total = exact_sum(plan.iter().filter(|t| views[t.index].in_route()).map(|t| t.still));
    let first = *alive.first().ok_or_else(|| RouteError::value("list index out of range"))?;
    views[first].why_mut().insert(
        "timing".into(),
        json!({"still": round_to(still_total, 1), "moving": round_to(moving, 1), "cap": cap, "dropped": Value::Array(dropped)}),
    );
    Ok(alive.into_iter().map(|i| views[i].clone()).collect())
}

fn spot_score(v: &View) -> Result<f64> {
    let why = v.why.as_ref().ok_or(RouteError::Missing("why"))?;
    match why.get("spot") {
        None => Ok(0.0),
        Some(s) => s.as_f64().ok_or_else(|| RouteError::value("spot score is not a number")),
    }
}

/// The park duration and time scaling, after the timing and the stretch: a park longer than `park_cap` that
/// the timing did not time has its holds shortened in proportion; a park shorter than `park_min` has its still
/// times grown, its pans keeping their moving time; then every hold of the route is multiplied by `time_scale`.
pub fn park_duration(views: &mut [View], opts: &Opts) -> Result<()> {
    let scale = opts.time_scale;
    if scale <= 0.0 {
        return Err(RouteError::value("time_scale must be above 0"));
    }
    let route: Vec<usize> = (0..views.len()).filter(|&i| views[i].in_route() && views[i].cue.is_none()).collect();
    let holds: Vec<f64> = route.iter().map(|&i| views[i].hold_time()).collect::<Result<_>>()?;
    let total = exact_sum(holds);
    if route.is_empty() || total <= 0.0 {
        return Ok(());
    }
    let (cap, floor) = (opts.park_cap / scale, opts.park_min / scale);
    let timed = views[0].why.as_ref().and_then(|w| w.get("timing")).is_some_and(crate::view::truthy);
    if !timed && total > cap {
        for &i in &route {
            views[i].hold = Some(round_to(views[i].hold_time()? * cap / total, 2));
        }
    } else if total < floor {
        let mut shares = Vec::new();
        for &i in &route {
            shares.push(views[i].pan_share() * views[i].hold_time()?);
        }
        let moving = exact_sum(shares);
        let still = total - moving;
        let grow = if still > 0.0 { (floor - moving) / still } else { 1.0 };
        for &i in &route {
            let v = &mut views[i];
            let travel = v.pan_share() * v.hold_time()?;
            v.hold = Some(round_to((v.hold_time()? - travel) * grow + travel, 2));
            if travel != 0.0 {
                v.pan = Some(round_to(div(travel, v.hold_time()?)?, 4));
            }
        }
    }
    if scale != 1.0 {
        for &i in &route {
            views[i].hold = Some(round_to(views[i].hold_time()? * scale, 2));
        }
    }
    Ok(())
}
