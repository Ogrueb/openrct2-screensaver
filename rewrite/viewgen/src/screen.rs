//! Where world points and the content box fall on the screen.

use spots::bounds::{Bounds, OVERVIEW_SCREEN};

const MAX_ZOOM: i32 = 3;

/// Screen-space x and y ranges.
pub type Extent = ((i64, i64), (i64, i64));

/// A tile coordinate pair turned to the camera's angle (any integer rotation, taken modulo four).
fn turned(x: i64, y: i64, rotation: i64) -> (i64, i64) {
    match rotation & 3 {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    }
}

/// Screen-space ranges of the content box at a rotation, as the plugin's fit does.
pub fn screen_extent(b: &Bounds, rotation: i64) -> Extent {
    let mut xs = (i64::MAX, i64::MIN);
    let mut ys = (i64::MAX, i64::MIN);
    for h in [b.z0, b.z1] {
        for (x, y) in [(b.x0, b.y0), (b.x1 + 1, b.y0), (b.x0, b.y1 + 1), (b.x1 + 1, b.y1 + 1)] {
            let (a, c) = turned(x, y, rotation);
            let sx = (c - a) * 32;
            let sy = (a + c) * 16 - h;
            xs = (xs.0.min(sx), xs.1.max(sx));
            ys = (ys.0.min(sy), ys.1.max(sy));
        }
    }
    (xs, ys)
}

/// The closest zoom, -2 to 3, whose screen holds the extent; the widest when none does.
pub fn fit_zoom(extent: Extent, screen: [i64; 2]) -> i32 {
    let ((x0, x1), (y0, y1)) = extent;
    (-2..=MAX_ZOOM)
        .find(|&zoom| {
            let scale = 2f64.powi(zoom);
            ((x1 - x0) as f64) <= screen[0] as f64 * scale && ((y1 - y0) as f64) <= screen[1] as f64 * scale
        })
        .unwrap_or(MAX_ZOOM)
}

/// The closest zoom at which the content box fits; a park whose footprint fits at zoom 0 or closer is shown
/// no wider than zoom 0.
pub fn overview_zoom(b: &Bounds, rotation: i64, screen: [i64; 2]) -> i32 {
    let flat = Bounds { z1: b.z0, ..b.clone() };
    let full = fit_zoom(screen_extent(b, rotation), screen);
    if fit_zoom(screen_extent(&flat, rotation), screen) <= 0 {
        full.min(0)
    } else {
        full
    }
}

/// `overview_zoom` for the window the overview is stored for.
pub fn overview_zoom_default(b: &Bounds, rotation: i64) -> i32 {
    overview_zoom(b, rotation, OVERVIEW_SCREEN)
}

/// Whether a view's centre lies off the content box on screen, at the view's angle.
pub fn outside_content(x: i64, y: i64, z: i64, rotation: i64, b: &Bounds) -> bool {
    let ((x0, x1), (y0, y1)) = screen_extent(b, rotation);
    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
    let (a, c) = match rotation & 3 {
        0 => (px, py),
        1 => (py, -px),
        2 => (-px, -py),
        _ => (-py, px),
    };
    let (sx, sy) = ((c - a) * 32.0, (a + c) * 16.0 - z as f64);
    !((x0 as f64) <= sx && sx <= x1 as f64 && (y0 as f64) <= sy && sy <= y1 as f64)
}

/// A world point (x, y in world units, z height) as zoom-0 screen pixels.
pub fn screen_point(x: f64, y: f64, z: f64, rotation: i64) -> (f64, f64) {
    let (a, b) = match rotation.rem_euclid(4) {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    };
    (b - a, (a + b) / 2.0 - z)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Bounds {
        Bounds { x0: 0, y0: 0, x1: 9, y1: 9, z0: 0, z1: 80, cx: 5.0, cy: 5.0, zm: 40 }
    }

    #[test]
    fn extent_covers_the_box_corners() {
        let ((x0, x1), (y0, y1)) = screen_extent(&bounds(), 0);
        assert_eq!((x0, x1), (-320, 320));
        assert_eq!((y0, y1), (-80, 320));
    }

    #[test]
    fn a_small_park_is_shown_no_wider_than_zoom_zero() {
        assert_eq!(overview_zoom_default(&bounds(), 0), -1);
        assert_eq!(fit_zoom(((0, 5000), (0, 100)), [1920, 1080]), 2);
    }
}
