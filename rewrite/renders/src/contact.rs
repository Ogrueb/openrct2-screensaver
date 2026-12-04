//! The contact sheet's pieces: the overlays drawn over a render, the route frame, and the labels.

use routes::View;
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};
use spots::exact::ExactSum;

use crate::geometry::to_screen;
use crate::playlist::PlaylistPark;
use crate::text::{float_of, html_escape};
use crate::{Error, Result};

/// The size screens are judged at: width and height in pixels.
pub type Size = [i64; 2];

/// The sheet's picture size in the overlay's own units.
const SHEET: (f64, f64) = (480.0, 270.0);

fn turn_symbol(turn: i64) -> &'static str {
    match turn {
        1 => "\u{21bb}",
        2 => "\u{21bb}\u{21bb}",
        _ => "\u{21ba}",
    }
}

/// The view's centre in world pixels: the middle of its tile, and its height.
fn centre(view: &View) -> (i64, i64, i64) {
    (view.x as i64 * 32 + 16, view.y as i64 * 32 + 16, view.z)
}

fn projected(view: &View, rotation: i64) -> (f64, f64) {
    let (x, y, z) = centre(view);
    let (sx, sy) = to_screen(x, y, z, rotation);
    (sx as f64, sy)
}

fn zoom_scale(zoom: i64) -> f64 {
    2f64.powi(zoom.clamp(-1000, 1000) as i32)
}

/// An SVG over a view's render: a line toward the next view (solid where the view pans there, dashed where
/// it cuts, cut at the frame's edge), and the angle and zoom changes on the way.
pub fn overlay(view: &View, rotation: i64, after: &View, after_rotation: i64, size: Size) -> String {
    let (w, h) = SHEET;
    let mut parts: Vec<String> = Vec::new();
    let pan = view.pan.unwrap_or(0.0);
    let zoom = view.zoom.unwrap_or(0);
    let next_zoom = after.zoom.unwrap_or(0);
    let here = projected(view, rotation);
    let there = projected(after, rotation);
    let scale = w / (size[0] as f64 * zoom_scale(zoom));
    let (dx, dy) = ((there.0 - here.0) * scale, (there.1 - here.1) * scale);
    if dx.abs() + dy.abs() >= 2.0 {
        let along_x = if dx != 0.0 { (w / 2.0 - 6.0) / dx.abs() } else { 1.0 };
        let along_y = if dy != 0.0 { (h / 2.0 - 6.0) / dy.abs() } else { 1.0 };
        let t = 1f64.min(along_x).min(along_y);
        let (x1, y1) = (w / 2.0 + dx * t, h / 2.0 + dy * t);
        let screens = (dx * dx / (w * w) + dy * dy / (h * h)).sqrt();
        parts.push(format!(
            "<line{} x1=\"{}\" y1=\"{}\" x2=\"{:.1}\" y2=\"{:.1}\" marker-end=\"url(#{})\"/>",
            if pan > 0.0 { "" } else { " class=\"cut\"" },
            (w / 2.0) as i64,
            (h / 2.0) as i64,
            x1,
            y1,
            if pan > 0.0 { "head" } else { "headcut" }
        ));
        parts.push(format!("<circle cx=\"{}\" cy=\"{}\" r=\"4\"/>", (w / 2.0) as i64, (h / 2.0) as i64));
        if t < 1.0 {
            let lift = if y1 < h / 2.0 { 14.0 } else { -8.0 };
            parts.push(format!(
                "<text x=\"{:.1}\" y=\"{:.1}\">{:.1} screens</text>",
                x1.max(40.0).min(w - 40.0),
                (y1 + lift).max(14.0).min(h - 6.0),
                screens
            ));
        }
    }
    let mut notes: Vec<String> = Vec::new();
    let turn = (after_rotation - rotation).rem_euclid(4);
    if turn != 0 {
        notes.push(format!("{} angle {}", turn_symbol(turn), after_rotation));
    }
    if next_zoom != zoom {
        notes.push(format!("zoom {} {}", if next_zoom < zoom { "in" } else { "out" }, next_zoom));
    }
    if !notes.is_empty() {
        parts.push(format!(
            "<text class=\"note\" x=\"8\" y=\"{}\">{}</text>",
            h as i64 - 8,
            html_escape(&notes.join(" \u{b7} "))
        ));
    }
    if parts.is_empty() {
        return String::new();
    }
    format!(
        "<svg viewBox=\"0 0 {} {}\"><defs><marker id=\"head\" viewBox=\"0 0 10 10\" refX=\"8\" refY=\"5\" \
         markerWidth=\"6\" markerHeight=\"6\" orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker>\
         <marker id=\"headcut\" class=\"cut\" viewBox=\"0 0 10 10\" refX=\"8\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" \
         orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker></defs>{}</svg>",
        w as i64,
        h as i64,
        parts.concat()
    )
}

/// `TRACK` and the ride, for the two views of a ride-following pan, from a build's scores.
pub fn track_label(why: Option<&Value>) -> Result<String> {
    let Some(table) = why.and_then(Value::as_object) else {
        return Ok(String::new());
    };
    let ride = match table.get("ride") {
        None | Some(Value::Null) => return Ok(String::new()),
        Some(ride) => ride,
    };
    let given = match table.get("name") {
        Some(name) if parkdata::pyval::truthy(name) => {
            name.as_str().ok_or_else(|| Error::value("expected string or bytes-like object"))?
        }
        _ => "",
    };
    let stripped = strip_colour_codes(given);
    let name = parkdata::pytext::strip(&stripped);
    let name = if name.is_empty() { format!("ride {}", pipeline::text::python_str(ride)) } else { name.to_owned() };
    let end = table.get("end").is_some_and(parkdata::pyval::truthy);
    Ok(format!("TRACK {}, {}", name, if end { "end" } else { "start" }))
}

/// Removes the `{CODE}` colour codes (capital letters, digits and underscores between braces).
fn strip_colour_codes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_uppercase() || chars[j].is_ascii_digit() || chars[j] == '_') {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && chars[j] == '}' {
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `EVENT` and what a view waits for or plays, for views from a park's companion plugins.
pub fn event_label(view: &View) -> String {
    if view.has_show() {
        let show = view.show.as_ref();
        let name = show.map_or_else(|| "None".to_owned(), |s| s.get("name").map_or_else(|| "None".to_owned(), pipeline::text::python_str));
        return format!("EVENT show {name}");
    }
    let animation = view.animation.as_deref();
    if animation.is_some_and(|a| !a.is_empty()) || view.has_cue() {
        let cut = view.cue.as_ref().and_then(|c| c.get("cut")).is_some_and(parkdata::pyval::truthy);
        return format!("EVENT {}{}", animation.unwrap_or("cue"), if cut { ", cut-in" } else { "" });
    }
    String::new()
}

/// A digest of a park's views as built, in the form the settings page compares.
pub fn views_key(views: &Value) -> String {
    let text = parkdata::pyjson::dumps(&sorted_keys(views));
    hex(&Sha1::digest(text.as_bytes()))
}

fn sorted_keys(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut pairs: Vec<(&String, &Value)> = m.iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(pairs.into_iter().map(|(k, x)| (k.clone(), sorted_keys(x))).collect::<Map<_, _>>())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted_keys).collect()),
        other => other.clone(),
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The build facts shown in a park's header on the contact sheet.
pub fn park_info(park: &PlaylistPark) -> Result<String> {
    let views = &park.views;
    let mut moving_terms = Vec::new();
    let mut holds = Vec::new();
    for v in views {
        let hold = v.hold.unwrap_or(0.0);
        moving_terms.push(v.pan.unwrap_or(0.0) * hold);
        holds.push(hold);
    }
    let moving = moving_terms.into_iter().exact_sum();
    let events = views.iter().filter(|v| event_view(v)).count();
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let visit = park.park_time.unwrap_or_else(|| holds.into_iter().exact_sum());
    let parts = [
        format!("{} view{}", views.len(), plural(views.len())),
        format!("{visit:.0} s per visit"),
        if moving != 0.0 { format!("{moving:.0} s moving") } else { "held still".to_owned() },
        if events > 0 { format!("{} event view{}", events, plural(events)) } else { String::new() },
        if park.variants > 0 { format!("{} alternative order{}", park.variants, plural(park.variants)) } else { String::new() },
        park.key.clone().unwrap_or_else(|| park.file_name.clone()),
    ];
    Ok(parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} "))
}

fn event_view(v: &View) -> bool {
    v.animation.as_deref().is_some_and(|a| !a.is_empty()) || v.has_show() || v.has_cue()
}

/// The frame of a park's "total" render: the overview's centre and angle, zoomed out from the overview's zoom
/// until every view's centre sits inside the frame (with room for its number).
pub fn total_frame(views: &[View], angles: &[i64], size: Size) -> Result<(View, i64)> {
    let first = views.first().ok_or_else(|| Error::value("list index out of range"))?;
    let angle = *angles.first().ok_or_else(|| Error::value("list index out of range"))?;
    let middle = projected(first, angle);
    let points: Vec<(f64, f64)> = views.iter().map(|v| projected(v, angle)).collect();
    let mut zoom = first.zoom.unwrap_or(0);
    while zoom < 5 {
        let half_w = size[0] as f64 * zoom_scale(zoom) * 0.45;
        let half_h = size[1] as f64 * zoom_scale(zoom) * 0.42;
        if points.iter().all(|&(px, py)| (px - middle.0).abs() <= half_w && (py - middle.1).abs() <= half_h) {
            break;
        }
        zoom += 1;
    }
    let mut frame = first.clone();
    frame.zoom = Some(zoom);
    Ok((frame, angle))
}

/// An SVG over a park's total render: every view's centre numbered in play order and every line between them
/// (the last back to the first), solid where the view pans on and dashed where it cuts.
pub fn route_overlay(views: &[View], frame: &View, rotation: i64, size: Size) -> String {
    let (w, h) = SHEET;
    let scale = w / (size[0] as f64 * zoom_scale(frame.zoom.unwrap_or(0)));
    let middle = projected(frame, rotation);
    let points: Vec<(f64, f64)> = views
        .iter()
        .map(|v| {
            let (px, py) = projected(v, rotation);
            (w / 2.0 + (px - middle.0) * scale, h / 2.0 + (py - middle.1) * scale)
        })
        .collect();
    let mut parts: Vec<String> = Vec::new();
    let n = views.len();
    for k in 0..if n > 1 { n } else { 0 } {
        let ((x0, y0), (x1, y1)) = (points[k], points[(k + 1) % n]);
        let d = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        if d < 22.0 {
            continue;
        }
        let (ux, uy) = ((x1 - x0) / d, (y1 - y0) / d);
        let pan = views[k].pan.unwrap_or(0.0) > 0.0;
        parts.push(format!(
            "<line{} x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" marker-end=\"url(#{})\"/>",
            if pan { "" } else { " class=\"cut\"" },
            x0 + ux * 9.0,
            y0 + uy * 9.0,
            x1 - ux * 11.0,
            y1 - uy * 11.0,
            if pan { "thead" } else { "theadcut" }
        ));
    }
    let mut spots: Vec<(f64, f64, Vec<usize>)> = Vec::new();
    for (k, &(x, y)) in points.iter().enumerate() {
        match spots.iter_mut().find(|sp| (sp.0 - x).abs() < 4.0 && (sp.1 - y).abs() < 4.0) {
            Some(spot) => spot.2.push(k + 1),
            None => spots.push((x, y, vec![k + 1])),
        }
    }
    for (x, y, numbers) in &spots {
        let text = numbers.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
        let half = 8f64.max(3.3 * text.chars().count() as f64 + 4.0);
        parts.push(format!(
            "<g transform=\"translate({:.1} {:.1})\"><g class=\"lab\"><rect class=\"num\" x=\"{:.1}\" y=\"-8\" width=\"{:.1}\" height=\"16\" rx=\"8\"/>\
             <text class=\"num\" x=\"0\" y=\"0\">{}</text></g></g>",
            x,
            y,
            -half,
            half * 2.0,
            text
        ));
    }
    format!(
        "<svg viewBox=\"0 0 {} {}\"><defs><marker id=\"thead\" viewBox=\"0 0 10 10\" refX=\"8\" refY=\"5\" \
         markerWidth=\"5\" markerHeight=\"5\" orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker>\
         <marker id=\"theadcut\" class=\"cut\" viewBox=\"0 0 10 10\" refX=\"8\" refY=\"5\" markerWidth=\"5\" markerHeight=\"5\" \
         orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker></defs>{}</svg>",
        w as i64,
        h as i64,
        parts.concat()
    )
}

/// The `float(...)` of a view's `hold` as the file holds it.
pub fn hold_of(view: &Map<String, Value>) -> Result<f64> {
    view.get("hold").map_or(Ok(0.0), float_of)
}
