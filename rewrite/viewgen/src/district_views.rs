//! Groups the close-ups into districts, each with a home angle and zoom that its close-ups take up unless a
//! change earns its place.

use std::collections::{BTreeMap, HashMap};

use spots::exact::ExactSum;
use spots::pool::{Candidate, Pool};
use spots::scene::Map;

use crate::error::{Result, ViewError};
use crate::options::ViewOptions;
use crate::points::spot_points;
use crate::pyround::{round_int, round_to};
use crate::view::{DistrictSummary, View, Why};
use crate::watershed::districts_of;

fn quotient(a: f64, b: f64) -> Result<f64> {
    if b == 0.0 {
        Err(ViewError::Degenerate("division by zero"))
    } else {
        Ok(a / b)
    }
}

/// A view's spot as a candidate from each angle (the last of equals wins).
fn angles_of<'a>(pool: &'a Pool, v: &View) -> Result<HashMap<Option<u32>, &'a Candidate>> {
    let (zoom, key, cell) = v.spot.ok_or(ViewError::Degenerate("a close-up without a spot"))?;
    let level = pool.levels.get(&zoom).ok_or(ViewError::Degenerate("no such zoom level"))?;
    Ok(level.iter().filter(|c| c.spot == key && c.cell == cell).map(|c| (c.rotation, c)).collect())
}

/// The best candidate at a zoom, from an angle, whose cell holds the view's anchor.
fn containing<'a>(pool: &'a Pool, v: &View, zoom: i32, rotation: Option<u32>, screen_height: i64) -> Option<&'a Candidate> {
    let height = screen_height as f64 * 2f64.powi(zoom);
    let mut best: Option<&Candidate> = None;
    for c in pool.levels.get(&zoom)?.iter() {
        let half = c.cell as f64 / 2.0;
        if c.rotation == rotation
            && (c.aim[0] - v.x as f64).abs() <= half
            && (c.aim[1] - v.y as f64).abs() <= half
            && (c.aim[2] - v.z as f64).abs() <= height / 2.0
            && best.is_none_or(|b| c.score > b.score)
        {
            best = Some(c);
        }
    }
    best
}

fn rotation_key(v: &View) -> Result<Option<u32>> {
    let r = v.rotation.ok_or(ViewError::Degenerate("a view without a rotation"))?;
    Ok(u32::try_from(r).ok())
}

fn move_to(v: &mut View, c: &Candidate) {
    v.x = round_int(c.aim[0]);
    v.y = round_int(c.aim[1]);
    v.z = round_int(c.aim[2]);
}

/// What makes two close-ups the same: position, zoom and angle.
type ViewKey = (i64, i64, i64, i32, Option<i64>);

#[derive(Clone, Copy, PartialEq)]
enum Change {
    Angle,
    Zoom,
}

/// A park's close-ups grouped into districts (the watershed of the element density over the spot points), each
/// with a home angle and zoom. A close-up keeps the home settings unless a change earns its place; at most
/// `change_budget` of the close-ups change, the smallest gains reverting first; close-ups that end up identical
/// merge, the hold going to the one kept. Returns the summary for the scores file.
pub fn district_views(views: &mut Vec<View>, pool: &Pool, map: &Map, opts: &ViewOptions) -> Result<Option<DistrictSummary>> {
    let close: Vec<usize> = views.iter().enumerate().filter(|(_, v)| v.is_close()).map(|(i, _)| i).collect();
    if close.len() < 2 {
        return Ok(None);
    }
    let points = spot_points(pool, map, opts)?;
    if points.is_empty() {
        return Ok(None);
    }
    let found = districts_of(&points, map, &pool.bounds, &opts.detect)?;
    let district_at: HashMap<(i64, i64), usize> = found.tiles.iter().copied().collect();
    let screen_height = opts.district_views.screen[1];
    for &i in &close {
        let t = (views[i].x, views[i].y);
        let district = match district_at.get(&t) {
            Some(&d) => d,
            None => {
                let mut near: Option<(i64, usize)> = None;
                for &(u, d) in &found.tiles {
                    let dist = (u.0 - t.0).pow(2) + (u.1 - t.1).pow(2);
                    if near.is_none_or(|(b, _)| dist < b) {
                        near = Some((dist, d));
                    }
                }
                near.ok_or(ViewError::Degenerate("no labelled tile"))?.1
            }
        };
        views[i].district = Some(Some(district as i64));
    }
    let district_of = |v: &View| v.district.flatten().unwrap_or(-1);
    let mut homes: BTreeMap<i64, (i64, i32)> = BTreeMap::new();
    let mut ids: Vec<i64> = close.iter().map(|&i| district_of(&views[i])).collect();
    ids.sort_unstable();
    ids.dedup();
    for d in ids {
        let members: Vec<&View> = close.iter().map(|&i| &views[i]).filter(|v| district_of(v) == d).collect();
        let mut by_angle = [0.0f64; 4];
        for (r, slot) in by_angle.iter_mut().enumerate() {
            let mut scores = Vec::with_capacity(members.len());
            for v in &members {
                scores.push(angles_of(pool, v)?.get(&Some(r as u32)).map_or(0.0, |c| c.score));
            }
            *slot = scores.into_iter().exact_sum();
        }
        let mut by_zoom: Vec<(i32, f64)> = Vec::new();
        for v in &members {
            let own = angles_of(pool, v)?.get(&rotation_key(v)?).map(|c| c.score).ok_or(ViewError::Degenerate("no candidate at the view's angle"))?;
            match by_zoom.iter_mut().find(|e| e.0 == v.zoom) {
                Some(e) => e.1 += own,
                None => by_zoom.push((v.zoom, own)),
            }
        }
        let mut angle = 0usize;
        for r in 1..4 {
            if by_angle[r] > by_angle[angle] {
                angle = r;
            }
        }
        let mut zoom = by_zoom.first().copied().ok_or(ViewError::Degenerate("a district without close-ups"))?;
        for &(z, s) in &by_zoom[1..] {
            if (s, z) > (zoom.1, zoom.0) {
                zoom = (z, s);
            }
        }
        homes.insert(d, (angle as i64, zoom.0));
    }
    let (seen_limit, gain) = (opts.district_views.home_seen, opts.district_views.home_gain);
    let mut changes: Vec<(f64, usize, Change)> = Vec::new();
    let mut spot_counts: Vec<(([f64; 3], i64), usize)> = Vec::new();
    for &i in &close {
        let (_, key, cell) = views[i].spot.ok_or(ViewError::Degenerate("a close-up without a spot"))?;
        match spot_counts.iter_mut().find(|e| e.0 == (key, cell)) {
            Some(e) => e.1 += 1,
            None => spot_counts.push(((key, cell), 1)),
        }
    }
    for &i in &close {
        let district = district_of(&views[i]);
        let (home_r, home_z) = *homes.get(&district).ok_or(ViewError::Degenerate("no home"))?;
        let (_, key, cell) = views[i].spot.ok_or(ViewError::Degenerate("a close-up without a spot"))?;
        let mut kept: Vec<(f64, Change)> = Vec::new();
        let mut repeat = false;
        let cands = angles_of(pool, &views[i])?;
        let mut own = *cands.get(&rotation_key(&views[i])?).ok_or(ViewError::Degenerate("no candidate at the view's angle"))?;
        let shown_again = spot_counts.iter().find(|e| e.0 == (key, cell)).is_some_and(|e| e.1 > 1);
        if shown_again {
            repeat = true;
        } else if views[i].rotation != Some(home_r) {
            match cands.get(&u32::try_from(home_r).ok()) {
                None => kept.push((f64::INFINITY, Change::Angle)),
                Some(at_home) if at_home.seen < seen_limit && own.seen >= (1.0 + gain) * at_home.seen => {
                    kept.push((quotient(own.seen, at_home.seen)?, Change::Angle));
                }
                Some(at_home) => {
                    let v = &mut views[i];
                    move_to(v, at_home);
                    v.rotation = Some(home_r);
                    own = at_home;
                }
            }
        }
        if views[i].zoom != home_z {
            let rotation = rotation_key(&views[i])?;
            match containing(pool, &views[i], home_z, rotation, screen_height) {
                None => kept.push((f64::INFINITY, Change::Zoom)),
                Some(at_home) if own.score >= (1.0 + gain) * at_home.score => {
                    kept.push((quotient(own.score, at_home.score)?, Change::Zoom));
                }
                Some(at_home) => {
                    let v = &mut views[i];
                    move_to(v, at_home);
                    v.zoom = home_z;
                }
            }
        }
        let v = &mut views[i];
        v.home = Some((home_r, home_z));
        if let Some(Why::Pick(w)) = &mut v.why {
            w.district = Some(district);
            w.home = Some((home_r, home_z));
            if repeat {
                w.repeat = Some(true);
            }
        } else {
            return Err(ViewError::Degenerate("a close-up without reasons"));
        }
        for (g, kind) in kept {
            changes.push((g, i, kind));
        }
    }
    let budget = ((opts.district_views.change_budget * close.len() as f64) as i64).max(0) as usize;
    changes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    while changes.len() > budget {
        let (_, i, kind) = changes.remove(0);
        let (home_r, home_z) = views[i].home.ok_or(ViewError::Degenerate("no home"))?;
        if kind == Change::Angle {
            let c = *angles_of(pool, &views[i])?.get(&u32::try_from(home_r).ok()).ok_or(ViewError::Degenerate("no candidate at the home angle"))?;
            let v = &mut views[i];
            move_to(v, c);
            v.rotation = Some(home_r);
        } else {
            let rotation = rotation_key(&views[i])?;
            let c = containing(pool, &views[i], home_z, rotation, screen_height).ok_or(ViewError::Degenerate("no candidate at the home zoom"))?;
            let v = &mut views[i];
            move_to(v, c);
            v.zoom = home_z;
        }
    }
    for &i in &close {
        let kept: Vec<String> = changes
            .iter()
            .filter(|c| c.1 == i)
            .map(|c| if c.2 == Change::Angle { "angle" } else { "zoom" }.to_string())
            .collect();
        if let Some(w) = views[i].pick_why_mut() {
            w.kept = Some(kept);
        }
    }
    // close-ups made identical by the home settings merge into one
    let mut seen: Vec<(ViewKey, usize)> = Vec::new();
    let mut gone: Vec<usize> = Vec::new();
    for &i in &close {
        let v = &views[i];
        let key = (v.x, v.y, v.z, v.zoom, v.rotation);
        match seen.iter().find(|e| e.0 == key) {
            Some(&(_, first)) => {
                let hold = views[first].hold.ok_or(ViewError::Degenerate("a view has no hold"))? + views[i].hold.ok_or(ViewError::Degenerate("a view has no hold"))?;
                views[first].hold = Some(round_to(hold, 3));
                gone.push(i);
            }
            None => seen.push((key, i)),
        }
    }
    for &i in gone.iter().rev() {
        views.remove(i);
    }
    let loose = views.iter().filter(|v| !v.is_close()).count() as i64;
    let homes_json: serde_json::Map<String, serde_json::Value> =
        homes.iter().map(|(d, (r, z))| (d.to_string(), serde_json::json!([r, z]))).collect();
    Ok(Some(DistrictSummary {
        districts: found.groups.len(),
        points: points.len(),
        homes: homes_json,
        changed: changes.len(),
        merged: views.len() as i64 - seen.len() as i64 - loose,
    }))
}
