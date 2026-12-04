//! The box around a park's built content, as the generator measures it.

use serde_json::{json, Value};
use spots::bounds::Bounds;

/// The share of the weight ignored at each end when measuring a park's extent.
const TRIM: f64 = 0.01;

/// The lowest and highest of weighted values once `TRIM` of the weight is dropped at each end; `(None, None)`
/// for no values.
pub fn trimmed_range(values: &[(i64, i64)]) -> (Option<i64>, Option<i64>) {
    let total: i64 = values.iter().map(|&(_, w)| w).sum();
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let (mut lo, mut hi, mut seen) = (None, None, 0i64);
    for (value, weight) in sorted {
        seen += weight;
        if lo.is_none() && seen as f64 > total as f64 * TRIM {
            lo = Some(value);
        }
        if hi.is_none() && seen as f64 >= total as f64 * (1.0 - TRIM) {
            hi = Some(value);
        }
    }
    (lo, hi)
}

/// The content box as the dict the playlist and the scores file carry.
pub fn bounds_value(b: &Bounds) -> Value {
    json!({"x0": b.x0, "y0": b.y0, "x1": b.x1, "y1": b.y1, "z0": b.z0, "z1": b.z1, "cx": b.cx, "cy": b.cy, "zm": b.zm})
}

/// The box as the route stages take it.
pub fn content_box(b: &Bounds) -> routes::geometry::ContentBox {
    routes::geometry::ContentBox { x0: b.x0, y0: b.y0, x1: b.x1, y1: b.y1, z0: b.z0, z1: b.z1 }
}

/// Whether a view's centre lies off the content box on screen at the view's angle (positions may be fractions:
/// views from the editor keep the camera's exact place).
pub fn outside_content(x: f64, y: f64, z: i64, rotation: i64, b: &Bounds) -> bool {
    let ((x0, x1), (y0, y1)) = viewgen::screen::screen_extent(b, rotation);
    let (px, py) = (x + 0.5, y + 0.5);
    let (a, c) = match rotation & 3 {
        0 => (px, py),
        1 => (py, -px),
        2 => (-px, -py),
        _ => (-py, px),
    };
    let (sx, sy) = ((c - a) * 32.0, (a + c) * 16.0 - z as f64);
    !((x0 as f64) <= sx && sx <= x1 as f64 && (y0 as f64) <= sy && sy <= y1 as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_ends_are_dropped() {
        let mut values: Vec<(i64, i64)> = (0..100).map(|v| (v, 1)).collect();
        values.push((500, 1));
        assert_eq!(trimmed_range(&values), (Some(1), Some(99)));
        assert_eq!(trimmed_range(&[]), (None, None));
    }
}
