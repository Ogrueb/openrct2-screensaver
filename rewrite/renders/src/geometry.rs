//! Screen geometry shared by the contact sheet and the drawing page: how OpenRCT2 projects world points.

fn turned(x: i64, y: i64, rotation: i64) -> (i64, i64) {
    match rotation & 3 {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    }
}

/// World coordinates to zoom-0 screen coordinates, the sheet's way: the vertical is a true half.
pub fn to_screen(x: i64, y: i64, z: i64, rotation: i64) -> (i64, f64) {
    let (a, b) = turned(x, y, rotation);
    (b - a, (a + b) as f64 / 2.0 - z as f64)
}

/// The same projection on whole pixels, as the drawing page's render plan places a picture.
pub fn to_screen_whole(x: i64, y: i64, z: i64, rotation: i64) -> (i64, i64) {
    let (a, b) = turned(x, y, rotation);
    (b - a, (a + b).div_euclid(2) - z)
}

/// Screen coordinates back to the world `(x, y)` on the plane at height `z`.
pub fn to_world(sx: f64, sy: f64, z: i64, rotation: i64) -> (f64, f64) {
    let a = sy + z as f64 - sx / 2.0;
    let b = sy + z as f64 + sx / 2.0;
    match rotation & 3 {
        0 => (a, b),
        1 => (-b, a),
        2 => (-a, -b),
        _ => (b, -a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projections() {
        assert_eq!(to_screen(1616, 1616, 80, 0), (0, 1536.0));
        assert_eq!(to_screen_whole(1, 2, 0, 0), (1, 1));
        assert_eq!(to_world(128.0, 1788.0, 0, 0), (1724.0, 1852.0));
    }
}
