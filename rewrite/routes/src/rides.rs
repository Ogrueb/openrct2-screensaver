//! Pans along rides: a pair of views at the ends of a moving ride's longest straight run of track.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

use serde_json::{json, Value};
use spots::fill::Rasters;
use spots::occlusion::is_hidden;
use spots::scene::Map;

use crate::error::{Result, RouteError};
use crate::geometry::{box_hull, outside_share, pan_length, ContentBox, Eye, Point};
use crate::num::{modulo, pow2, round_int, round_to, hypot};
use crate::opts::Opts;
use crate::parkscene::RideScene;
use crate::placement::{path_fill, void_at};
use crate::track::{track_parts, track_run, Spot, Tile, Tiles};
use crate::view::{Table, View};

/// The direction a piece was built in, as a tile step (OpenRCT2 CoordsDirectionDelta).
const DIRECTION_VECTORS: [(f64, f64); 4] = [(-1.0, 0.0), (0.0, 1.0), (1.0, 0.0), (0.0, -1.0)];

/// How a run looks from its best angle.
#[derive(Debug, Clone, Copy)]
struct Best {
    score: f64,
    rotation: i64,
    length: f64,
    fill: f64,
    visible: f64,
    edge: f64,
    void: f64,
}

/// The runs judged for one ride, and why runs were turned down.
#[derive(Default)]
struct Judging {
    judged: HashMap<(Spot, Spot), Option<Best>>,
    failed: Vec<(&'static str, i64)>,
}

impl Judging {
    fn fail(&mut self, reason: &'static str) {
        match self.failed.iter_mut().find(|(r, _)| *r == reason) {
            Some((_, n)) => *n += 1,
            None => self.failed.push((reason, 1)),
        }
    }
}

struct Context<'a> {
    opts: &'a Opts,
    map: &'a Map,
    scene: &'a RideScene<'a>,
    rasters: Option<&'a Rasters>,
    hulls: Vec<Vec<Point>>,
    max_top: i64,
    screen: [f64; 2],
    fill_win: [f64; 2],
    zoom: i64,
}

impl Context<'_> {
    /// Whether the run floats far above everything around it for much of its length.
    fn floats(&self, tiles: &Tiles, path: &[Tile]) -> Result<bool> {
        let mut floating = 0usize;
        for &(x, y) in path {
            let mut top = 0i64;
            for dx in -2..=2 {
                for dy in -2..=2 {
                    if let Some(index) = self.map.tile_index(x + dx, y + dy) {
                        for e in self.map.tiles[index].elements.iter().filter(|e| e.kind != 2) {
                            top = top.max(i64::from(e.clear) * 8);
                        }
                    }
                    if let Some(ground) = self.map.ground(x + dx, y + dy) {
                        top = top.max(i64::from(ground) * 8);
                    }
                }
            }
            let height = tiles.get(&(x, y)).ok_or(RouteError::Missing("track tile"))?;
            if height as f64 > top as f64 + self.opts.ride_float {
                floating += 1;
            }
        }
        Ok(floating as f64 / path.len() as f64 > self.opts.ride_floating)
    }

    /// The share of the run's track that an angle shows: not under ground, not under water, nothing in front.
    fn visible(&self, tiles: &Tiles, path: &[Tile], r: i64) -> Result<f64> {
        let mut shown = 0usize;
        for &(x, y) in path {
            let height = tiles.get(&(x, y)).ok_or(RouteError::Missing("track tile"))?;
            let above_ground = height >= i64::from(self.map.ground(x, y).unwrap_or(0)) * 8;
            let above_water = !self.scene.water || height >= i64::from(self.map.water(x, y).unwrap_or(0)) * 8;
            if above_ground && above_water && !is_hidden(self.map, x, y, height + 16, modulo(r, 4) as u32, self.max_top, None) {
                shown += 1;
            }
        }
        Ok(shown as f64 / path.len() as f64)
    }

    /// Judges one run: the angle where it is longest over the most content, showing enough of the track, with
    /// no window off the content box. Whether any angle passes.
    fn judge(&self, tiles: &Tiles, state: &mut Judging, a: Spot, b: Spot, path: &[Tile]) -> Result<bool> {
        let opts = self.opts;
        if state.judged.len() as i64 >= opts.ride_tries {
            return Ok(false);
        }
        if self.floats(tiles, path)? {
            state.fail("floating");
            state.judged.insert((a, b), None);
            return Ok(false);
        }
        let samples = opts.path_samples.max(1);
        let mut best: Option<Best> = None;
        for r in 0..4 {
            if opts.angle_weight(r)? <= 0.0 {
                continue;
            }
            let va = Eye { x: a.0 as f64, y: a.1 as f64, z: (a.2 + 16) as f64, rotation: r };
            let vb = Eye { x: b.0 as f64, y: b.1 as f64, z: (b.2 + 16) as f64, rotation: r };
            let length = pan_length(&va, &vb) / pow2(self.zoom);
            let fill = match self.rasters {
                Some(rasters) => path_fill(rasters, &va, &vb, self.zoom, self.fill_win, opts.fill_land, samples)?,
                None => 1.0,
            };
            let (mut edge, mut void) = (0.0f64, 0.0f64);
            for i in 0..=samples {
                let k = i as f64 / samples as f64;
                let vk = Eye {
                    x: a.0 as f64 + (b.0 - a.0) as f64 * k,
                    y: a.1 as f64 + (b.1 - a.1) as f64 * k,
                    z: a.2 as f64 + (b.2 - a.2) as f64 * k + 16.0,
                    rotation: r,
                };
                edge = edge.max(outside_share(&self.hulls[r as usize], &vk, self.zoom, self.screen, 16, 9)?);
                if let Some(rasters) = self.rasters {
                    void = void.max(void_at(rasters, r, [vk.x, vk.y, vk.z], self.zoom, self.fill_win));
                }
            }
            let visible = self.visible(tiles, path, r)?;
            let score = length * fill * (0.7 + 0.3 * visible);
            if edge > opts.ride_edge {
                state.fail("edge");
            } else if void > opts.ride_void {
                state.fail("void");
            } else if fill < opts.ride_fill {
                state.fail("fill");
            } else if visible < opts.ride_visible {
                state.fail("visible");
            } else if best.is_none_or(|known| score > known.score) {
                best = Some(Best { score, rotation: r, length, fill, visible, edge, void });
            }
        }
        state.judged.insert((a, b), best);
        Ok(best.is_some())
    }
}

/// A run that passed, ready to become a pair of views.
struct Found {
    score: f64,
    ride: i64,
    count: usize,
    a: Spot,
    b: Spot,
    chord: f64,
    rotation: i64,
    length: f64,
    fill: f64,
    visible: f64,
    edge: f64,
    void: f64,
    along: f64,
    back: f64,
}

fn later(p: &Found, q: &Found) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    let f = |x: f64, y: f64| y.partial_cmp(&x).unwrap_or(Equal);
    f(p.score, q.score)
        .then_with(|| q.ride.cmp(&p.ride))
        .then_with(|| q.count.cmp(&p.count))
        .then_with(|| q.a.cmp(&p.a))
        .then_with(|| q.b.cmp(&p.b))
        .then_with(|| f(p.chord, q.chord))
        .then_with(|| q.rotation.cmp(&p.rotation))
        .then_with(|| f(p.length, q.length))
        .then_with(|| f(p.fill, q.fill))
        .then_with(|| f(p.visible, q.visible))
        .then_with(|| f(p.edge, q.edge))
        .then_with(|| f(p.void, q.void))
        .then_with(|| f(p.along, q.along))
        .then_with(|| f(p.back, q.back))
}

fn table(pairs: Vec<(&str, Value)>) -> Table {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// Pans along rides: a ride whose vehicles move (and which is open, `ride_status`) and whose visible track has
/// `ride_tiles` tiles or more gives a pair of views at the ends of its longest straight run inside the park's
/// content, at `ride_zoom` and the track's height, in the direction the ride's trains run, from the angle where
/// the run is longest on screen weighted by the frame fill along it. Up to `ride_pans` pairs per park, the runs
/// scoring most first, one per ride. Records the rides, and the runs turned down, on the overview's `why`.
pub fn ride_pans(
    views: &mut [View],
    scene: &RideScene,
    area: Option<&ContentBox>,
    opts: &Opts,
    rasters: Option<&Rasters>,
) -> Result<Vec<View>> {
    let limit = opts.ride_pans;
    let Some(area) = area else {
        return Ok(views.to_vec());
    };
    if limit == 0 || views.first().is_none_or(|v| !v.is_overview()) || scene.rides.is_empty() {
        return Ok(views.to_vec());
    }
    let screen = opts.screen.map(|n| n as f64);
    let zoom = opts.ride_zoom;
    let mut moving: HashSet<i64> = scene.vehicles.iter().filter(|v| v[4] != 0).map(|v| v[3]).collect();
    match opts.ride_status.as_str() {
        "open" => moving.retain(|r| scene.info.get(r).is_some_and(|i| i.status == 1)),
        "any" => {}
        _ => return Err(RouteError::value("ride_status must be \"open\" or \"any\"")),
    }
    let mut tiles: Vec<(i64, Tiles)> = Vec::new();
    let mut place: HashMap<i64, usize> = HashMap::new();
    for &((x, y, base), ride) in scene.rides.iter() {
        if moving.contains(&ride) {
            let at = *place.entry(ride).or_insert_with(|| {
                tiles.push((ride, Tiles::new()));
                tiles.len() - 1
            });
            let known = tiles[at].1.get(&(x, y)).unwrap_or(base * 8);
            tiles[at].1.set((x, y), known.min(base * 8));
        }
    }
    let map = scene.map;
    let context = Context {
        opts,
        map,
        scene,
        rasters,
        hulls: (0..4).map(|r| box_hull(area, r)).collect(),
        max_top: map.tiles.iter().map(|t| map.tile_top(t)).max().unwrap_or(0),
        screen,
        fill_win: opts.fill_screen(),
        zoom,
    };
    let name_of = |ride: i64| scene.info.get(&ride).map(|i| i.name.clone());
    let mut runs: Vec<Found> = Vec::new();
    let mut turned_down: Vec<Value> = Vec::new();
    for (ride, t) in &tiles {
        if (t.len() as i64) < opts.ride_tiles {
            continue;
        }
        let mut state = Judging::default();
        let mut run = None;
        for part in track_parts(t) {
            if (part.len() as i64) < opts.ride_run as i64 {
                break;
            }
            run = track_run(&part, area, opts, |_, a, b, path| context.judge(t, &mut state, a, b, path))?;
            if run.is_some() || state.judged.len() as i64 >= opts.ride_tries {
                break;
            }
        }
        let Some(run) = run else {
            if !state.judged.is_empty() {
                let failed: Table = state.failed.iter().map(|(k, n)| ((*k).to_owned(), json!(n))).collect();
                turned_down.push(json!({"ride": ride, "name": name_of(*ride), "tiles": t.len(),
                                        "runs": state.judged.len(), "failed": failed}));
            }
            continue;
        };
        let (chord, mut a, mut b) = (run.chord, run.a, run.b);
        let best = state
            .judged
            .get(&(a, b))
            .copied()
            .flatten()
            .ok_or_else(|| RouteError::value("an accepted run was not judged"))?;
        let (ux, uy) = ((b.0 - a.0) as f64 / chord, (b.1 - a.1) as f64 / chord);
        let on_path: HashSet<Tile> = run.path.iter().copied().collect();
        let mut along = 0.0f64;
        for &((x, y, _), (piece_ride, direction)) in scene.pieces.iter() {
            if piece_ride == *ride && on_path.contains(&(x, y)) {
                let (dx, dy) = DIRECTION_VECTORS[modulo(direction, 4) as usize];
                along += dx * ux + dy * uy;
            }
        }
        for v in scene.vehicles {
            let (vx, vy, v_ride, velocity, orientation) = (v[0], v[1], v[3], v[4], v[5]);
            if v_ride == *ride && velocity != 0 && on_path.contains(&(vx, vy)) {
                let angle = orientation as f64 / 32.0 * 2.0 * PI;
                let sign = if velocity > 0 { 1.0 } else { -1.0 };
                along += opts.ride_heading * (-angle.cos() * ux + angle.sin() * uy) * sign;
            }
        }
        if along < 0.0 {
            std::mem::swap(&mut a, &mut b);
        }
        let (ex, ey) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
        let unit = pan_length(
            &Eye { x: 0.0, y: 0.0, z: 0.0, rotation: best.rotation },
            &Eye { x: ex / chord, y: ey / chord, z: 0.0, rotation: best.rotation },
        );
        let back = (chord / 2.0).min(opts.ride_overshoot * screen[0] * pow2(zoom) / unit.max(1e-6));
        if back > 0.0 {
            let k = 1.0 - back / chord;
            let (bx, by) = (a.0 as f64 + ex * k, a.1 as f64 + ey * k);
            let mut nearest: Option<(f64, Tile)> = None;
            for &q in &run.path {
                let d = hypot(q.0 as f64 - bx, q.1 as f64 - by);
                if nearest.is_none_or(|(known, _)| d < known) {
                    nearest = Some((d, q));
                }
            }
            let (_, near) = nearest.ok_or_else(|| RouteError::value("empty path"))?;
            b = (round_int(bx)?, round_int(by)?, t.get(&near).ok_or(RouteError::Missing("track tile"))?);
        }
        runs.push(Found {
            score: best.score,
            ride: *ride,
            count: t.len(),
            a,
            b,
            chord,
            rotation: best.rotation,
            length: best.length,
            fill: best.fill,
            visible: best.visible,
            edge: best.edge,
            void: best.void,
            along,
            back: round_to(back, 1),
        });
    }
    runs.sort_by(later);
    let close: Vec<usize> = (0..views.len()).filter(|&i| views[i].is_close()).collect();
    let mut report: Vec<Value> = Vec::new();
    let mut added: Vec<View> = Vec::new();
    for found in runs.iter().take(limit.max(0) as usize) {
        let (a, b) = (found.a, found.b);
        let mut nearest: Option<(f64, usize)> = None;
        for &i in &close {
            let d = hypot(views[i].x - a.0 as f64, views[i].y - a.1 as f64);
            if nearest.is_none_or(|(known, _)| d < known) {
                nearest = Some((d, i));
            }
        }
        let district = nearest.map_or(Value::Null, |(_, i)| views[i].extra.get("_district").cloned().unwrap_or(Value::Null));
        let why = table(vec![
            ("ride", json!(found.ride)),
            ("name", json!(name_of(found.ride))),
            ("run", json!(round_to(found.chord, 1))),
            ("trackTiles", json!(found.count)),
            ("px", json!(round_int(found.length)?)),
            ("fill", json!(round_to(found.fill, 3))),
            ("visible", json!(round_to(found.visible, 2))),
            ("edge", json!(round_to(found.edge, 2))),
            ("void", json!(round_to(found.void, 2))),
            ("direction", json!(round_to(found.along, 1))),
            ("pulledBack", json!(found.back)),
        ]);
        for (end, (x, y, z)) in [a, b].into_iter().enumerate() {
            let mut end_why = why.clone();
            end_why.insert("end".into(), json!(end));
            let mut view = crate::placement::blank_view();
            view.x = x as f64;
            view.y = y as f64;
            view.z = z + 16;
            view.zoom = Some(zoom);
            view.hold = Some(opts.view_time);
            view.rotation = Some(found.rotation);
            view.fixed = Some(true);
            view.ride = Some(found.ride);
            view.ride_end = Some(end as i64);
            view.why = Some(end_why);
            view.extra.insert("_district".into(), district.clone());
            added.push(view);
        }
        let mut entry = why;
        entry.insert("from".into(), json!([a.0, a.1]));
        entry.insert("to".into(), json!([b.0, b.1]));
        entry.insert("tiles".into(), json!(found.count));
        entry.insert("rotation".into(), json!(found.rotation));
        report.push(Value::Object(entry));
    }
    if !turned_down.is_empty() {
        views[0].why_mut().insert("ridesTurnedDown".into(), Value::Array(turned_down));
    }
    if added.is_empty() {
        return Ok(views.to_vec());
    }
    let over = close.len() as i64 + (added.len() / 2) as i64 - opts.count;
    let mut drop: Vec<usize> = Vec::new();
    if over > 0 {
        let loose: Vec<usize> = close.iter().copied().filter(|&i| !views[i].is_fixed()).collect();
        let mut keyed: Vec<(usize, f64)> = Vec::new();
        for i in loose {
            keyed.push((i, views[i].hold_time()?));
        }
        keyed.sort_by(|p, q| p.1.partial_cmp(&q.1).unwrap_or(std::cmp::Ordering::Equal));
        let loose: Vec<usize> = keyed.into_iter().map(|(i, _)| i).collect();
        drop = loose.into_iter().take(over as usize).collect();
    }
    views[0].why_mut().insert("rides".into(), Value::Array(report));
    let rest: Vec<usize> = (0..views.len()).filter(|&i| views[i].animation.is_some() || views[i].show.is_some()).collect();
    let same = |i: usize, set: &[usize]| set.iter().any(|&j| views[i] == views[j]);
    let mut out: Vec<View> = (0..views.len()).filter(|&i| !same(i, &rest) && !same(i, &drop)).map(|i| views[i].clone()).collect();
    out.extend(added);
    out.extend(rest.iter().map(|&i| views[i].clone()));
    Ok(out)
}
