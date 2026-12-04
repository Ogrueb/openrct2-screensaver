//! Fill along a pan, and the stages that move or add views by it: nudges and beads.

use serde_json::{json, Value};
use spots::fill::Rasters;

use crate::error::{Result, RouteError};
use crate::geometry::{pan_length, tile_centre, Eye};
use crate::num::{div, exact_sum, hypot, modulo, pow2, round_int, round_to};
use crate::opts::Opts;
use crate::view::{Table, View};

/// An offset tried for a nudge: its score, the move and the view's own fill there.
type Offset = (f64, i64, i64, f64);

/// The raster fill of a window centred on a camera.
pub fn fill_at(rasters: &Rasters, rotation: i64, at: [f64; 3], zoom: i64, screen: [f64; 2], land: f64) -> f64 {
    rasters.fill(modulo(rotation, 4) as u32, at, zoom.clamp(-1000, 1000) as i32, screen, land)
}

/// The share of a window that shows neither content nor bare land or water.
pub fn void_at(rasters: &Rasters, rotation: i64, at: [f64; 3], zoom: i64, screen: [f64; 2]) -> f64 {
    1.0 - fill_at(rasters, rotation, at, zoom, screen, 1.0)
}

/// Mean frame fill of windows along the straight pan from `a` to `b` at a zoom, in a's angle.
pub fn path_fill(rasters: &Rasters, a: &Eye, b: &Eye, zoom: i64, screen: [f64; 2], land: f64, samples: i64) -> Result<f64> {
    let mut total = 0.0;
    for i in 0..samples.max(0) {
        let t = (i as f64 + 0.5) / samples as f64;
        let at = [a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t];
        total += fill_at(rasters, a.rotation, at, zoom, screen, land);
    }
    div(total, samples as f64)
}

fn movable(v: &View) -> bool {
    !(v.is_overview() || v.is_fixed() || v.is_bead() || v.ride.is_some() || v.animation.is_some() || v.show.is_some())
}

fn eye_of(v: &View, x: i64, y: i64) -> Result<Eye> {
    Ok(Eye { x: x as f64, y: y as f64, z: v.z as f64, rotation: v.rotation()? })
}

/// Pans over content: each generated close-up's anchor may move within `nudge` of its cell to the offset
/// where the pans into and out of it sweep the most content, as long as its own frame fill keeps
/// `nudge_keep` of what it had. Views are taken in play order, each seeing the ones before it moved.
pub fn nudge_pans(views: &mut [View], rasters: Option<&Rasters>, opts: &Opts) -> Result<()> {
    let share = opts.nudge;
    let Some(rasters) = rasters.filter(|_| share != 0.0) else {
        return Ok(());
    };
    let screen = opts.screen.map(|n| n as f64);
    let fill_win = opts.fill_screen();
    let (land, keep, samples) = (opts.fill_land, opts.nudge_keep, opts.path_samples.max(1));
    let mut report = Vec::new();
    for i in 0..views.len() {
        if !movable(&views[i]) {
            continue;
        }
        let v = views[i].clone();
        let mut neighbours: Vec<(usize, bool)> = Vec::new();
        if i > 0 && !views[i - 1].is_overview() {
            neighbours.push((i - 1, true));
        }
        if i + 1 < views.len() {
            neighbours.push((i + 1, false));
        }
        // (neighbour's camera, the pan's zoom, whether the neighbour comes first); short pans do not count
        let mut long: Vec<(Eye, i64, bool)> = Vec::new();
        for (n, first) in neighbours {
            let (other, mine) = (views[n].eye()?, v.eye()?);
            let (a, b) = if first { (other, mine) } else { (mine, other) };
            let zoom = views[n].zoom_level()?.max(v.zoom_level()?);
            if pan_length(&a, &b) >= screen[0] * pow2(zoom) / 4.0 {
                long.push((other, zoom, first));
            }
        }
        if long.is_empty() {
            continue;
        }
        let own = fill_at(rasters, v.rotation()?, [v.x, v.y, v.z as f64], v.zoom_level()?, fill_win, land);
        let reach = share * 32.0 * pow2(v.zoom_level()?);
        let mut steps: Vec<i64> = Vec::new();
        for k in [-2.0, -1.0, 0.0, 1.0, 2.0] {
            steps.push(round_int(reach * k / 2.0)?);
        }
        steps.sort_unstable();
        steps.dedup();
        let mut best: Option<Offset> = None;
        let mut start: Option<f64> = None;
        for &dx in &steps {
            for &dy in &steps {
                let (mx, my) = (v.tile().0 + dx, v.tile().1 + dy);
                let fill = if dx == 0 && dy == 0 {
                    own
                } else {
                    fill_at(rasters, v.rotation()?, [mx as f64, my as f64, v.z as f64], v.zoom_level()?, fill_win, land)
                };
                if fill < keep * own {
                    continue;
                }
                let moved = eye_of(&v, mx, my)?;
                let mut scores = Vec::new();
                for &(n, zoom, first) in &long {
                    let (a, b) = if first { (n, moved) } else { (moved, n) };
                    scores.push(path_fill(rasters, &a, &b, zoom, fill_win, land, samples)?);
                }
                let score = exact_sum(scores) / long.len() as f64;
                if dx == 0 && dy == 0 {
                    start = Some(score);
                }
                let better = match best {
                    None => true,
                    Some((s, bx, by, _)) => {
                        score > s + 1e-9 || (score > s - 1e-9 && dx.abs() + dy.abs() < bx.abs() + by.abs())
                    }
                };
                if better {
                    best = Some((score, dx, dy, fill));
                }
            }
        }
        let (Some((score, dx, dy, fill)), Some(start)) = (best, start) else {
            continue;
        };
        if (dx == 0 && dy == 0) || score < start + 0.01 {
            continue;
        }
        let (from, to) = ([v.tile().0, v.tile().1], [v.tile().0 + dx, v.tile().1 + dy]);
        let target = &mut views[i];
        target.x = to[0] as f64;
        target.y = to[1] as f64;
        let moved = json!({"from": from, "to": to, "path": [round_to(start, 3), round_to(score, 3)],
                           "fill": [round_to(own, 3), round_to(fill, 3)]});
        target.why_mut().insert("nudge".into(), moved.clone());
        report.push(moved);
    }
    if !report.is_empty() {
        if let Some(first) = views.first_mut() {
            first.why_mut().insert("nudges".into(), Value::Array(report));
        }
    }
    Ok(())
}

/// A spot the picker left unchosen, as the pool lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub score: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub rotation: Option<i64>,
    pub spot_score: f64,
    pub seen: f64,
    pub fill: f64,
}

/// The pool's candidates per zoom level, levels in ascending order.
pub type Levels = std::collections::BTreeMap<i64, Vec<Candidate>>;

enum Slot {
    Original(usize),
    Bead(Box<View>),
}

/// A pass-through view on a pan longer than `bead_seconds` of travel, from the spots the picker left unchosen
/// between a quarter and three quarters of the way along, within `bead_band` of the screen's height off the
/// line, the best score first.
pub fn bead_views(views: &mut [View], levels: Option<&Levels>, opts: &Opts) -> Result<Vec<View>> {
    let Some(levels) = levels.filter(|_| opts.beads) else {
        return Ok(views.to_vec());
    };
    let screen = opts.screen.map(|n| n as f64);
    let band_px = opts.bead_seconds * opts.route_speed;
    let off_max = opts.bead_band * screen[1];
    let close: Vec<usize> = (0..views.len()).filter(|&i| views[i].is_close()).collect();
    let mut taken: std::collections::HashSet<(i64, i64)> = views.iter().map(View::tile).collect();
    let mut report: Vec<Value> = Vec::new();
    let mut out: Vec<Slot> = (0..views.len()).map(Slot::Original).collect();
    let hold = round_to(opts.bead_still / (1.0 - opts.bead_pan), 3);
    for pair in close.windows(2) {
        let (a, b) = (&views[pair[0]], &views[pair[1]]);
        if a.ride.is_some() && a.ride == b.ride {
            continue;
        }
        let zoom = a.zoom_level()?.max(b.zoom_level()?);
        let tolerance = opts.threshold_or_tolerance(zoom);
        let r = a.rotation()?;
        let sa = tile_centre(a.x, a.y, a.z as f64, r);
        let sb = tile_centre(b.x, b.y, b.z as f64, r);
        let length = hypot(sb.0 - sa.0, sb.1 - sa.1);
        let on_screen = length / pow2(zoom);
        if on_screen <= band_px * tolerance {
            continue;
        }
        let mut entry = Table::new();
        entry.insert("from".into(), json!([a.tile().0, a.tile().1]));
        entry.insert("to".into(), json!([b.tile().0, b.tile().1]));
        entry.insert("zoom".into(), json!(zoom));
        entry.insert("px".into(), json!(round_int(on_screen)?));
        entry.insert("band".into(), json!(round_int(band_px * tolerance)?));
        let margin = (screen[0] * pow2(zoom) / 4.0).max(0.0);
        let mut best: Option<(&Candidate, f64, f64)> = None;
        let mut closer: Vec<i64> = levels.keys().rev().copied().filter(|&l| l <= zoom).collect();
        if levels.contains_key(&(zoom + 1)) {
            closer.push(zoom + 1);
        }
        for level in &closer {
            if best.is_some() {
                break;
            }
            for c in &levels[level] {
                if c.rotation != Some(r) || taken.contains(&(round_int(c.x)?, round_int(c.y)?)) {
                    continue;
                }
                let sc = tile_centre(c.x, c.y, c.z, r);
                let t = div((sc.0 - sa.0) * (sb.0 - sa.0) + (sc.1 - sa.1) * (sb.1 - sa.1), length * length)?;
                if !(0.25..=0.75).contains(&t) || t * length < margin || (1.0 - t) * length < margin {
                    continue;
                }
                let off = div(((sc.0 - sa.0) * (sb.1 - sa.1) - (sc.1 - sa.1) * (sb.0 - sa.0)).abs(), length)?;
                if off > off_max * pow2(zoom) {
                    continue;
                }
                if best.is_none_or(|(known, _, _)| c.score > known.score) {
                    best = Some((c, t, off));
                }
            }
        }
        let Some((c, t, off)) = best else {
            let mut missed = entry.clone();
            missed.insert("bead".into(), Value::Null);
            report.push(Value::Object(missed));
            continue;
        };
        let level = closer
            .iter()
            .copied()
            .find(|l| levels[l].contains(c))
            .ok_or_else(|| RouteError::value("a candidate is in no level"))?;
        let (bx, by) = (round_int(c.x)?, round_int(c.y)?);
        let mut why = Table::new();
        why.insert("bead".into(), json!(true));
        why.insert("spot".into(), json!(round_to(c.spot_score, 3)));
        why.insert("seen".into(), json!(round_to(c.seen, 3)));
        why.insert("fill".into(), json!(round_to(c.fill, 3)));
        why.insert("along".into(), json!(round_to(t, 2)));
        why.insert("off".into(), json!(round_int(off / pow2(zoom))?));
        why.insert("level".into(), json!(level));
        why.insert("pan".into(), Value::Object(entry.clone()));
        let bead = View {
            x: bx as f64,
            y: by as f64,
            z: round_int(c.z)?,
            zoom: Some(zoom),
            hold: Some(hold),
            rotation: Some(r),
            pan: Some(opts.bead_pan),
            bead: Some(true),
            why: Some(why),
            ..blank_view()
        };
        let at = out
            .iter()
            .position(|slot| match slot {
                Slot::Original(i) => views[*i] == views[pair[1]],
                Slot::Bead(v) => **v == views[pair[1]],
            })
            .ok_or_else(|| RouteError::value("view not in list"))?;
        taken.insert(bead.tile());
        out.insert(at, Slot::Bead(Box::new(bead)));
        let mut placed = entry;
        placed.insert("bead".into(), json!([bx, by]));
        placed.insert("along".into(), json!(round_to(t, 2)));
        report.push(Value::Object(placed));
    }
    if !report.is_empty() {
        if let Some(first) = views.first_mut() {
            first.why_mut().insert("beads".into(), Value::Array(report));
        }
    }
    Ok(out
        .into_iter()
        .map(|slot| match slot {
            Slot::Original(i) => views[i].clone(),
            Slot::Bead(v) => *v,
        })
        .collect())
}

/// A view with only the required members, for struct update.
pub fn blank_view() -> View {
    View {
        x: 0.0,
        y: 0.0,
        z: 0,
        zoom: None,
        hold: None,
        rotation: None,
        pan: None,
        overview: None,
        fixed: None,
        bead: None,
        ride: None,
        ride_end: None,
        animation: None,
        show: None,
        cue: None,
        why: None,
        pan_changes: None,
        zoom_threshold: None,
        show_at: None,
        extra: Table::new(),
    }
}
