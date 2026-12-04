//! Views of a park's towers.

use spots::fill::Rasters;
use spots::scene::Map;

use crate::error::{Result, ViewError};
use crate::options::ViewOptions;
use crate::points::tower_points;
use crate::pyround::{round_int, round_to};
use crate::screen::screen_point;
use crate::view::{TowerReport, TowerWhy, View, Why};

/// Views of the towers `tower_points` finds, at most `tower_views` of them: each tower no close-up already shows
/// whole gets a view of its own, centred on it at mid-height, from the nearest close-up's angle unless another
/// angle's frame fill beats it by a quarter. Tower views take the median close-up score for their hold; over
/// `count`, the lowest-scoring close-ups go (`scores` follows the views after the overview).
///
/// `None` when the park has no towers, otherwise whether any view was added.
pub fn tower_views(views: &mut Vec<View>, scores: &mut Vec<f64>, map: &Map, rasters: Option<&Rasters>, opts: &ViewOptions) -> Result<Option<bool>> {
    if views.is_empty() {
        return Err(ViewError::Degenerate("no views"));
    }
    let towers = tower_points(map, &opts.detect)?;
    if towers.is_empty() {
        return Ok(None);
    }
    let screen = opts.screen;
    let (zoom_min, zoom_max) = (opts.spots.zoom_min, opts.spots.zoom_max);
    let limit = opts.towers.limit;
    let close: Vec<View> = views.iter().filter(|v| v.is_close()).cloned().collect();
    let mut added: Vec<View> = Vec::new();
    let mut report: Vec<TowerReport> = Vec::new();
    let fill_window = [0, 1].map(|i| (screen[i] as f64 * opts.spots.fill_window).round_ties_even());
    for t in &towers {
        if added.len() as i64 >= limit {
            break;
        }
        let (height, t_z) = (t.height.unwrap_or(0), t.z);
        let (top, base) = (t_z + height * 4, t_z - height * 4);
        let mut zoom = zoom_min;
        while zoom < zoom_max && ((top - base) + 128) as f64 > opts.towers.fit * screen[1] as f64 * 2f64.powi(zoom as i32) {
            zoom += 1;
        }
        let fit = zoom as i32;
        let zoom = zoom_min.max(zoom - opts.towers.close) as i32;
        let mut entry = TowerReport { x: t.x, y: t.y, height, zoom, fit, shown_by: None, fills: None, dropped: None, view: None };
        // a tower taller than the window at this zoom is framed from its top down
        let window_h = screen[1] as f64 * 2f64.powi(zoom);
        let mut z = t_z;
        if (top - base) as f64 > window_h {
            z = round_int(top as f64 - (0.5 - opts.towers.top) * window_h);
        }
        let shows = |v: &View| -> Result<bool> {
            if v.zoom > fit {
                return Ok(false);
            }
            let rotation = v.rotation.ok_or(ViewError::Degenerate("a view without a rotation"))?;
            let (w, h) = (screen[0] as f64 * 2f64.powi(v.zoom), screen[1] as f64 * 2f64.powi(v.zoom));
            let (sx, sy) = screen_point(v.x as f64 * 32.0, v.y as f64 * 32.0, v.z as f64, rotation);
            let (tx, ty_top) = screen_point(t.x as f64 * 32.0, t.y as f64 * 32.0, top as f64, rotation);
            let ty_base = ty_top + (top - base) as f64;
            Ok((tx - sx).abs() <= w / 6.0 && sy - h / 2.0 <= ty_top && ty_base <= sy + h / 2.0)
        };
        let mut shown: Option<&View> = None;
        for v in close.iter().chain(added.iter()) {
            if shows(v)? {
                shown = Some(v);
                break;
            }
        }
        if let Some(v) = shown {
            entry.shown_by = Some([v.x, v.y, i64::from(v.zoom)]);
            report.push(entry);
            continue;
        }
        let mut nearest: Option<&View> = None;
        let mut nearest_gap = i64::MAX;
        for v in &close {
            let gap = (v.x - t.x).abs().max((v.y - t.y).abs());
            if gap < nearest_gap {
                nearest = Some(v);
                nearest_gap = gap;
            }
        }
        let mut rotation = match nearest {
            Some(v) => v.rotation.ok_or(ViewError::Degenerate("a view without a rotation"))?,
            None => views[0].rotation.unwrap_or(0),
        };
        if let Some(rasters) = rasters {
            let mut fills = [0.0f64; 4];
            for (r, slot) in fills.iter_mut().enumerate() {
                *slot = rasters.fill(r as u32, [t.x as f64, t.y as f64, z as f64], zoom, fill_window, opts.spots.fill_land);
            }
            entry.fills = Some(fills.map(|f| round_to(f, 2)));
            let mut best: Option<usize> = None;
            for r in 0..4usize {
                if opts.spots.angle_bias(r as u32)? > 0.0 {
                    let better = match best {
                        None => true,
                        Some(b) => (fills[r], i64::try_from(r).ok() == Some(rotation)) > (fills[b], i64::try_from(b).ok() == Some(rotation)),
                    };
                    if better {
                        best = Some(r);
                    }
                }
            }
            let best = best.ok_or(ViewError::Degenerate("no angle has a weight"))?;
            if fills[best] < opts.towers.fill {
                entry.dropped = Some("fill".to_string());
                report.push(entry);
                continue;
            }
            let own = usize::try_from(rotation).ok().and_then(|r| fills.get(r)).ok_or(ViewError::Degenerate("rotation out of range"))?;
            if *own < 0.8 * fills[best] {
                rotation = best as i64;
            }
        }
        added.push(View {
            x: t.x,
            y: t.y,
            z,
            zoom,
            rotation: Some(rotation),
            fixed: Some(true),
            why: Some(Why::Tower(TowerWhy { tower: height, tiles: t.tiles.unwrap_or(0), zoom, near: nearest.map(|v| v.x), fill: entry.fills })),
            tower: Some(true),
            district: Some(nearest.and_then(|v| v.district.flatten())),
            ..View::default()
        });
        entry.view = Some(rotation);
        report.push(entry);
    }
    views[0].overview_why_mut().towers = Some(report);
    if added.is_empty() {
        return Ok(Some(false));
    }
    let median = if scores.is_empty() {
        1.0
    } else {
        let mut sorted = scores.clone();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    };
    // within the park's count the lowest-scoring close-ups make room
    let mut over = views.len() as i64 + added.len() as i64 - opts.spots.count;
    let mut closes: Vec<usize> = views.iter().enumerate().filter(|(_, v)| v.is_close()).map(|(i, _)| i).collect();
    while over > 0 && !closes.is_empty() {
        let mut k = 0;
        for i in 1..closes.len() {
            if scores.get(i).ok_or(ViewError::Degenerate("scores shorter than views"))? < &scores[k] {
                k = i;
            }
        }
        if k >= scores.len() {
            return Err(ViewError::Degenerate("scores shorter than views"));
        }
        let at = closes.remove(k);
        views.remove(at);
        for c in closes.iter_mut().skip(k) {
            *c -= 1;
        }
        scores.remove(k);
        over -= 1;
    }
    for v in added {
        views.push(v);
        scores.push(median);
    }
    Ok(Some(true))
}
