//! Screen geometry of the views: world points on the zoom-0 screen, the content box's hull, pan lengths.

use crate::error::{Result, RouteError};
use crate::num::{div, hypot, modulo, pow2};

/// A camera position in tiles (x, y), world height z and angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub rotation: i64,
}

/// The park's content box: tile ranges and the height range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentBox {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    pub z0: i64,
    pub z1: i64,
}

pub type Point = (f64, f64);

/// World point to zoom-0 screen pixels (plugin/src/fit.ts toScreen).
pub fn screen_point(x: f64, y: f64, z: f64, rotation: i64) -> Point {
    let (a, b) = match modulo(rotation, 4) {
        0 => (x, y),
        1 => (y, -x),
        2 => (-x, -y),
        _ => (-y, x),
    };
    (b - a, (a + b) / 2.0 - z)
}

/// The tile centre of a view or eye on the screen, in a given angle.
pub fn tile_centre(x: f64, y: f64, z: f64, rotation: i64) -> Point {
    screen_point(x * 32.0 + 16.0, y * 32.0 + 16.0, z, rotation)
}

/// Zoom-0 screen pixels a pan from `a` to `b` covers, in a's angle.
pub fn pan_length(a: &Eye, b: &Eye) -> f64 {
    let sa = tile_centre(a.x, a.y, a.z, a.rotation);
    let sb = tile_centre(b.x, b.y, b.z, a.rotation);
    hypot(sb.0 - sa.0, sb.1 - sa.1)
}

/// The convex hull of 2-D points (monotone chain), counter-clockwise.
pub fn convex_hull(points: &[Point]) -> Vec<Point> {
    let mut pts: Vec<Point> = points.to_vec();
    pts.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Point, a: Point, b: Point| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let chain = |order: &mut dyn Iterator<Item = Point>| {
        let mut half: Vec<Point> = Vec::new();
        for q in order {
            while half.len() >= 2 && cross(half[half.len() - 2], half[half.len() - 1], q) <= 0.0 {
                half.pop();
            }
            half.push(q);
        }
        half
    };
    let mut lower = chain(&mut pts.iter().copied());
    let mut upper = chain(&mut pts.iter().rev().copied());
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The content box on screen at a rotation (zoom-0 px): the convex hull of its eight corners.
pub fn box_hull(b: &ContentBox, rotation: i64) -> Vec<Point> {
    let corners = [(b.x0, b.y0), (b.x1 + 1, b.y0), (b.x1 + 1, b.y1 + 1), (b.x0, b.y1 + 1)];
    let mut pts = Vec::with_capacity(8);
    for (x, y) in corners {
        for z in [b.z0, b.z1] {
            pts.push(screen_point((x * 32) as f64, (y * 32) as f64, z as f64, rotation));
        }
    }
    convex_hull(&pts)
}

/// The share of a view's window (screen at a zoom, centred on the view) that lies outside the content
/// box's hull on screen.
pub fn outside_share(hull: &[Point], view: &Eye, zoom: i64, screen: [f64; 2], nx: i64, ny: i64) -> Result<f64> {
    let (cx, cy) = tile_centre(view.x, view.y, view.z, view.rotation);
    let (w, h) = (screen[0] * pow2(zoom), screen[1] * pow2(zoom));
    let n = hull.len();
    let mut out = 0i64;
    for i in 0..nx.max(0) {
        let px = cx - w / 2.0 + w * (i as f64 + 0.5) / nx as f64;
        for j in 0..ny.max(0) {
            let py = cy - h / 2.0 + h * (j as f64 + 0.5) / ny as f64;
            let mut inside = n >= 3;
            for k in 0..n {
                let ((ax, ay), (bx, by)) = (hull[k], hull[(k + 1) % n]);
                if (bx - ax) * (py - ay) - (by - ay) * (px - ax) < 0.0 {
                    inside = false;
                    break;
                }
            }
            out += i64::from(!inside);
        }
    }
    if nx == 0 || ny == 0 {
        return Err(RouteError::value("division by zero"));
    }
    div(out as f64, (nx * ny) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_points_turn_with_the_angle() {
        assert_eq!(screen_point(32.0, 0.0, 0.0, 0), (-32.0, 16.0));
        assert_eq!(screen_point(32.0, 0.0, 0.0, 1), (-32.0, -16.0));
        assert_eq!(screen_point(1.0, 2.0, 3.0, 5), screen_point(1.0, 2.0, 3.0, 1));
    }

    #[test]
    fn hull_drops_inner_points() {
        let hull = convex_hull(&[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0), (1.0, 1.0), (1.0, 0.0)]);
        assert_eq!(hull, vec![(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
    }
}
