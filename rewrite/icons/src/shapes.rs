use crate::{msg, Error};
use std::f64::consts::PI;

pub type Pt = (f64, f64);

/// A drawable shape on the 24-unit grid.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Filled, even-odd.
    Poly(Vec<Pt>),
    /// A polyline with round joins and caps, with its width.
    Line(Vec<Pt>, f64),
    Ellipse { cx: f64, cy: f64, rx: f64, ry: f64, angle: f64 },
}

pub fn poly(p: &[Pt]) -> Shape {
    Shape::Poly(p.to_vec())
}

pub fn line(p: &[Pt], w: f64) -> Shape {
    Shape::Line(p.to_vec(), w)
}

pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Shape {
    Shape::Poly(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// Horizontal mirror on the 24-unit grid.
pub fn mirror(shapes: &[Shape]) -> Vec<Shape> {
    shapes
        .iter()
        .map(|s| match s {
            Shape::Poly(p) => Shape::Poly(p.iter().map(|&(x, y)| (24.0 - x, y)).collect()),
            Shape::Line(p, w) => Shape::Line(p.iter().map(|&(x, y)| (24.0 - x, y)).collect(), *w),
            Shape::Ellipse { cx, cy, rx, ry, angle } => {
                Shape::Ellipse { cx: 24.0 - cx, cy: *cy, rx: *rx, ry: *ry, angle: -angle }
            }
        })
        .collect()
}

fn map_pts(shape: &Shape, f: impl Fn(Pt) -> Pt) -> Shape {
    match shape {
        Shape::Poly(p) => Shape::Poly(p.iter().map(|&q| f(q)).collect()),
        Shape::Line(p, w) => Shape::Line(p.iter().map(|&q| f(q)).collect(), *w),
        e => e.clone(),
    }
}

pub fn gear() -> Vec<Shape> {
    let teeth = 8;
    let mut pts: Vec<Pt> = (0..teeth * 4)
        .map(|i| {
            let a = 2.0 * PI * (f64::from(i) - 0.5) / f64::from(teeth * 4);
            let r = if i % 4 < 2 { 10.2 } else { 7.6 };
            (12.0 + r * a.cos(), 12.0 + r * a.sin())
        })
        .collect();
    pts.push(pts[0]);
    let hole = (0..25).rev().map(|k| {
        let a = 2.0 * PI * f64::from(k) / 24.0;
        (12.0 + 3.4 * a.cos(), 12.0 + 3.4 * a.sin())
    });
    pts.extend(hole);
    vec![Shape::Poly(pts)]
}

pub fn circle(cx: f64, cy: f64, r: f64, n: u32, start: f64, end: f64) -> Vec<Pt> {
    (0..=n)
        .map(|k| {
            let a = start + (end - start) * f64::from(k) / f64::from(n);
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn full_circle(cx: f64, cy: f64, r: f64) -> Vec<Pt> {
    circle(cx, cy, r, 48, 0.0, 2.0 * PI)
}

/// A disc with rays, one per eighth turn in `angles`.
pub fn sun(cx: f64, cy: f64, r: f64, ray_in: f64, ray_out: f64) -> Vec<Shape> {
    let mut shapes = vec![Shape::Poly(full_circle(cx, cy, r))];
    for i in 0..8 {
        let a = 2.0 * PI * f64::from(i) / 8.0;
        shapes.push(Shape::Line(
            vec![(cx + ray_in * a.cos(), cy + ray_in * a.sin()), (cx + ray_out * a.cos(), cy + ray_out * a.sin())],
            1.9,
        ));
    }
    shapes
}

fn default_sun() -> Vec<Shape> {
    sun(12.0, 12.0, 4.6, 6.6, 9.6)
}

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// A crescent: a disc less one shifted up and right.
pub fn moon() -> Vec<Shape> {
    let (r, cx, cy) = (8.5, 12.0, 12.0);
    let (ox, oy, rc) = (cx + 4.2, cy - 3.2, 7.0);
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    for k in 0..240 {
        let a = 2.0 * PI * f64::from(k) / 240.0;
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if (x - ox).powi(2) + (y - oy).powi(2) > rc * rc {
            outer.push((a, (x, y)));
        }
    }
    for k in 0..240 {
        let a = 2.0 * PI * f64::from(k) / 240.0;
        let (x, y) = (ox + rc * a.cos(), oy + rc * a.sin());
        if (x - cx).powi(2) + (y - cy).powi(2) < r * r {
            inner.push((a, (x, y)));
        }
    }
    // Python's float `%`: the result takes the divisor's sign.
    let modulo = |a: f64, b: f64| {
        let m = a % b;
        if m != 0.0 && (m < 0.0) != (b < 0.0) {
            m + b
        } else {
            m
        }
    };
    let ordered = |arc: &[(f64, Pt)]| -> Vec<Pt> {
        let n = arc.len();
        let mut gap = 0;
        let mut best = f64::NEG_INFINITY;
        for i in 0..n {
            let prev = arc[(i + n - 1) % n].0;
            let d = modulo(arc[i].0 - prev, 2.0 * PI);
            if d > best {
                best = d;
                gap = i;
            }
        }
        arc[gap..].iter().chain(&arc[..gap]).map(|&(_, p)| p).collect()
    };
    let mut o = ordered(&outer);
    let mut i = ordered(&inner);
    if let (Some(&ol), Some(&i0), Some(&il)) = (o.last(), i.first(), i.last()) {
        if dist(ol, i0) > dist(ol, il) {
            i.reverse();
        }
    }
    o.extend(i);
    vec![Shape::Poly(o)]
}

pub fn cycle() -> Vec<Shape> {
    let mut out = sun(7.0, 7.0, 2.6, 3.9, 5.8);
    for shape in moon() {
        out.push(map_pts(&shape, |(x, y)| (16.8 + (x - 12.0) * 0.55, 16.8 + (y - 12.0) * 0.55)));
    }
    out.push(line(&[(18.5, 4.5), (4.5, 18.5)], 1.6));
    out
}

pub fn pencil() -> Vec<Shape> {
    let rot = |points: &[Pt]| -> Vec<Pt> {
        let (s, c) = (-45f64).to_radians().sin_cos();
        points.iter().map(|&(x, y)| (12.0 + (x - 12.0) * c - (y - 12.0) * s, 12.0 + (x - 12.0) * s + (y - 12.0) * c)).collect()
    };
    let body = rot(&[(6.5, 9.6), (17.0, 9.6), (17.0, 14.4), (6.5, 14.4)]);
    let cap = rot(&[(18.2, 9.6), (20.6, 9.6), (20.6, 14.4), (18.2, 14.4)]);
    let tip = rot(&[(5.3, 9.6), (5.3, 14.4), (1.6, 12.0)]);
    vec![Shape::Poly(body), Shape::Poly(cap), Shape::Poly(tip)]
}

/// Points on a circle from angle `a0` to `a1` in degrees (clockwise on screen).
pub fn arc(cx: f64, cy: f64, r: f64, a0: f64, a1: f64) -> Vec<Pt> {
    circle(cx, cy, r, 32, a0.to_radians(), a1.to_radians())
}

/// A filled arrowhead with its tip at `tip`, pointing along `angle` degrees.
pub fn head(tip: Pt, angle: f64, length: f64, half: f64) -> Shape {
    let a = angle.to_radians();
    let (uy, ux) = a.sin_cos();
    let (bx, by) = (tip.0 - ux * length, tip.1 - uy * length);
    Shape::Poly(vec![tip, (bx - uy * half, by + ux * half), (bx + uy * half, by - ux * half)])
}

pub fn turn_arrow(clockwise: bool) -> Vec<Shape> {
    let (a0, a1) = if clockwise { (-200.0, 50.0) } else { (20.0, 270.0) };
    let mut pts = arc(12.0, 13.0, 7.2, a0, a1);
    if !clockwise {
        pts.reverse();
    }
    let n = pts.len();
    let (end, before) = (pts[n - 1], pts[n - 3]);
    let ang = (end.1 - before.1).atan2(end.0 - before.0).to_degrees();
    let tip = (end.0 + ang.to_radians().cos() * 2.2, end.1 + ang.to_radians().sin() * 2.2);
    vec![Shape::Line(pts[..n - 2].to_vec(), 2.2), head(tip, ang, 5.2, 3.6)]
}

pub fn undo_arrow() -> Vec<Shape> {
    let mut pts = vec![(9.0, 9.0)];
    pts.extend(arc(13.5, 13.5, 4.5, -90.0, 90.0).into_iter().skip(1));
    pts.push((7.0, 18.0));
    vec![Shape::Line(pts, 2.2), head((3.5, 9.0), 180.0, 5.0, 3.8)]
}

pub fn magnifier(plus: bool) -> Vec<Shape> {
    let mut shapes = vec![
        Shape::Line(full_circle(10.5, 10.5, 6.2).into_iter().collect(), 2.2),
        line(&[(15.0, 15.0), (20.5, 20.5)], 3.0),
        line(&[(7.6, 10.5), (13.4, 10.5)], 2.0),
    ];
    if plus {
        shapes.push(line(&[(10.5, 7.6), (10.5, 13.4)], 2.0));
    }
    shapes
}

pub fn padlock(open: bool) -> Vec<Shape> {
    let shackle = if open { arc(17.5, 11.0, 4.2, 180.0, 360.0) } else { arc(12.0, 12.0, 4.2, 180.0, 360.0) };
    let body = poly(&[
        (5.5, 12.0), (18.5, 12.0), (18.5, 21.0), (5.5, 21.0), (5.5, 12.0),
        (11.0, 15.0), (13.0, 15.0), (13.0, 18.0), (11.0, 18.0), (11.0, 15.0),
    ]);
    let mut legs = Vec::new();
    if open {
        legs.push((13.3, 12.0));
        legs.extend(shackle);
        legs.push((21.7, 13.0));
    } else {
        legs.push((7.8, 12.0));
        legs.extend(shackle);
        legs.push((16.2, 12.0));
    }
    vec![body, Shape::Line(legs, 2.0)]
}

/// A four-pointed star.
pub fn sparkle(cx: f64, cy: f64, r: f64) -> Shape {
    let w = r * 0.28;
    Shape::Poly(vec![
        (cx, cy - r), (cx + w, cy - w), (cx + r, cy), (cx + w, cy + w),
        (cx, cy + r), (cx - w, cy + w), (cx - r, cy), (cx - w, cy - w),
    ])
}

pub fn events_lock(open: bool) -> Vec<Shape> {
    let mut shapes: Vec<Shape> =
        padlock(open).iter().map(|s| map_pts(s, |(x, y)| (x * 0.82 + 3.6, y * 0.82 + 4.2))).collect();
    shapes.extend([sparkle(5.2, 5.0, 3.6), sparkle(19.5, 4.2, 2.6), sparkle(12.0, 2.6, 1.9)]);
    shapes
}

pub fn trash() -> Vec<Shape> {
    vec![
        poly(&[(4.5, 5.5), (19.5, 5.5), (19.5, 7.5), (4.5, 7.5)]),
        poly(&[(9.5, 3.0), (14.5, 3.0), (14.5, 5.5), (9.5, 5.5)]),
        poly(&[
            (6.0, 8.8), (18.0, 8.8), (17.0, 21.0), (7.0, 21.0), (6.0, 8.8),
            (9.0, 11.0), (9.3, 19.0), (10.7, 19.0), (10.7, 11.0), (9.0, 11.0),
            (13.3, 11.0), (13.3, 19.0), (14.7, 19.0), (15.0, 11.0), (13.3, 11.0),
        ]),
    ]
}

pub fn target() -> Vec<Shape> {
    let mut c = Vec::new();
    for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        let (ox, oy) = (12.0 - sx * 8.5, 12.0 - sy * 8.5);
        c.push(line(&[(ox, oy + sy * 4.5), (ox, oy), (ox + sx * 4.5, oy)], 2.0));
    }
    c.push(Shape::Poly(full_circle(12.0, 12.0, 3.0)));
    c
}

const FRAME_OUTLINE: [Pt; 10] = [
    (3.0, 5.0), (21.0, 5.0), (21.0, 19.0), (3.0, 19.0), (3.0, 5.0),
    (5.0, 7.0), (5.0, 17.0), (19.0, 17.0), (19.0, 7.0), (5.0, 7.0),
];

pub fn frame_icon() -> Vec<Shape> {
    vec![poly(&FRAME_OUTLINE), line(&[(8.0, 12.0), (16.0, 12.0)], 1.6), line(&[(12.0, 9.5), (12.0, 14.5)], 1.6)]
}

pub fn map_icon() -> Vec<Shape> {
    vec![
        line(&[(3.0, 6.0), (9.0, 3.5), (15.0, 6.0), (21.0, 3.5), (21.0, 18.0), (15.0, 20.5), (9.0, 18.0), (3.0, 20.5), (3.0, 6.0)], 1.9),
        line(&[(9.0, 3.5), (9.0, 18.0)], 1.6),
        line(&[(15.0, 6.0), (15.0, 20.5)], 1.6),
    ]
}

pub fn pin() -> Vec<Shape> {
    vec![
        poly(&[
            (8.0, 3.0), (16.0, 3.0), (16.0, 4.8), (14.6, 4.8), (14.6, 10.5), (18.0, 14.0), (18.0, 15.5),
            (6.0, 15.5), (6.0, 14.0), (9.4, 10.5), (9.4, 4.8), (8.0, 4.8),
        ]),
        line(&[(12.0, 15.5), (12.0, 21.5)], 1.8),
    ]
}

pub fn bookmark_plus() -> Vec<Shape> {
    vec![
        line(&[(6.0, 3.0), (18.0, 3.0), (18.0, 21.0), (12.0, 16.5), (6.0, 21.0), (6.0, 3.0)], 2.0),
        line(&[(9.0, 9.0), (15.0, 9.0)], 2.0),
        line(&[(12.0, 6.0), (12.0, 12.0)], 2.0),
    ]
}

pub fn clock_back() -> Vec<Shape> {
    vec![
        Shape::Line(arc(12.5, 12.0, 8.0, -150.0, 180.0), 2.0),
        head((4.0, 9.0), 120.0, 4.6, 3.4),
        line(&[(12.5, 7.5), (12.5, 12.5), (16.0, 14.5)], 2.0),
    ]
}

pub fn copy_icon() -> Vec<Shape> {
    vec![
        line(&[(9.0, 9.0), (20.0, 9.0), (20.0, 20.0), (9.0, 20.0), (9.0, 9.0)], 2.0),
        line(&[(5.5, 15.5), (4.0, 15.5), (4.0, 4.0), (15.5, 4.0), (15.5, 5.5)], 2.0),
    ]
}

pub fn paste_icon() -> Vec<Shape> {
    vec![
        line(&[(8.0, 5.0), (5.0, 5.0), (5.0, 21.5), (19.0, 21.5), (19.0, 5.0), (16.0, 5.0)], 2.0),
        poly(&[(8.5, 3.0), (15.5, 3.0), (15.5, 7.0), (8.5, 7.0)]),
        line(&[(8.5, 11.5), (15.5, 11.5)], 1.6),
        line(&[(8.5, 15.0), (15.5, 15.0)], 1.6),
        line(&[(8.5, 18.5), (13.0, 18.5)], 1.6),
    ]
}

pub fn floppy() -> Vec<Shape> {
    vec![
        poly(&[
            (3.5, 3.5), (17.0, 3.5), (20.5, 7.0), (20.5, 20.5), (3.5, 20.5), (3.5, 3.5),
            (5.5, 5.5), (5.5, 18.5), (18.5, 18.5), (18.5, 7.8), (16.2, 5.5), (5.5, 5.5),
        ]),
        poly(&[(7.5, 5.5), (15.0, 5.5), (15.0, 10.0), (7.5, 10.0)]),
        poly(&[
            (7.5, 13.0), (16.5, 13.0), (16.5, 18.5), (7.5, 18.5), (7.5, 13.0),
            (9.3, 14.6), (9.3, 18.5), (14.7, 18.5), (14.7, 14.6), (9.3, 14.6),
        ]),
    ]
}

pub fn tray(up: bool) -> Vec<Shape> {
    let mut shapes = vec![line(&[(3.5, 14.0), (3.5, 20.0), (20.5, 20.0), (20.5, 14.0)], 2.0)];
    if up {
        shapes.push(line(&[(12.0, 16.0), (12.0, 7.0)], 2.0));
        shapes.push(head((12.0, 2.8), -90.0, 5.0, 4.0));
    } else {
        shapes.push(line(&[(12.0, 3.0), (12.0, 12.0)], 2.0));
        shapes.push(head((12.0, 16.6), 90.0, 5.0, 4.0));
    }
    shapes
}

pub fn reset_view() -> Vec<Shape> {
    let mut ring = arc(12.0, 12.0, 7.8, -60.0, 250.0);
    ring.reverse();
    vec![Shape::Line(ring, 2.2), head((17.6, 3.6), -20.0, 5.0, 3.8), Shape::Poly(full_circle(12.0, 12.0, 2.2))]
}

fn prev_park() -> Vec<Shape> {
    vec![
        poly(&[(4.0, 5.0), (6.6, 5.0), (6.6, 19.0), (4.0, 19.0)]),
        poly(&[(13.4, 5.0), (13.4, 19.0), (6.6, 12.0)]),
        poly(&[(20.4, 5.0), (20.4, 19.0), (13.6, 12.0)]),
    ]
}

fn prev_view() -> Vec<Shape> {
    vec![line(&[(14.5, 5.5), (8.0, 12.0), (14.5, 18.5)], 3.0)]
}

fn note() -> Vec<Shape> {
    vec![
        Shape::Ellipse { cx: 8.5, cy: 17.0, rx: 3.6, ry: 2.7, angle: -20.0 },
        poly(&[(10.6, 4.0), (12.4, 4.0), (12.4, 17.0), (10.6, 17.0)]),
        poly(&[(12.4, 4.0), (18.5, 6.5), (18.5, 10.0), (12.4, 7.5)]),
    ]
}

fn slash() -> Shape {
    line(&[(4.0, 4.0), (20.0, 20.0)], 2.2)
}

fn titles() -> Vec<Shape> {
    vec![
        poly(&FRAME_OUTLINE),
        poly(&[(7.0, 9.5), (17.0, 9.5), (17.0, 11.5), (7.0, 11.5)]),
        poly(&[(7.0, 13.0), (13.5, 13.0), (13.5, 15.0), (7.0, 15.0)]),
    ]
}

fn plus_of(shapes: &[Shape], more: Shape) -> Vec<Shape> {
    let mut v = shapes.to_vec();
    v.push(more);
    v
}

/// Every icon's name with its shapes, in file order.
pub fn icons() -> Vec<(&'static str, Vec<Shape>)> {
    vec![
        ("prev-park", prev_park()),
        ("next-park", mirror(&prev_park())),
        ("prev-view", prev_view()),
        ("next-view", mirror(&prev_view())),
        ("pause", vec![
            poly(&[(6.5, 5.0), (10.0, 5.0), (10.0, 19.0), (6.5, 19.0)]),
            poly(&[(14.0, 5.0), (17.5, 5.0), (17.5, 19.0), (14.0, 19.0)]),
        ]),
        ("play", vec![poly(&[(7.5, 4.5), (7.5, 19.5), (19.5, 12.0)])]),
        ("shuffle", vec![
            line(&[(3.0, 7.5), (7.5, 7.5), (14.5, 16.5), (18.0, 16.5)], 2.2),
            line(&[(3.0, 16.5), (7.5, 16.5), (14.5, 7.5), (18.0, 7.5)], 2.2),
            poly(&[(17.0, 3.5), (17.0, 11.5), (21.5, 7.5)]),
            poly(&[(17.0, 12.5), (17.0, 20.5), (21.5, 16.5)]),
        ]),
        ("music", note()),
        ("music-off", plus_of(&note(), slash())),
        ("titles", titles()),
        ("titles-off", plus_of(&titles(), slash())),
        ("settings", gear()),
        ("edit", pencil()),
        ("day", default_sun()),
        ("night", moon()),
        ("day-night", cycle()),
        ("close", vec![line(&[(6.0, 6.0), (18.0, 18.0)], 2.6), line(&[(18.0, 6.0), (6.0, 18.0)], 2.6)]),
        ("add", vec![line(&[(12.0, 4.5), (12.0, 19.5)], 2.6), line(&[(4.5, 12.0), (19.5, 12.0)], 2.6)]),
        ("less", vec![line(&[(4.5, 12.0), (19.5, 12.0)], 2.6)]),
        ("set-camera", target()),
        ("delete", trash()),
        ("rotate-left", mirror(&turn_arrow(true))),
        ("rotate-right", turn_arrow(true)),
        ("zoom-in", magnifier(true)),
        ("zoom-out", magnifier(false)),
        ("events-locked", events_lock(false)),
        ("events-unlocked", events_lock(true)),
        ("undo", undo_arrow()),
        ("redo", mirror(&undo_arrow())),
        ("reset-view", reset_view()),
        ("pin", pin()),
        ("frame", frame_icon()),
        ("map", map_icon()),
        ("checkpoint", bookmark_plus()),
        ("restore", clock_back()),
        ("copy", copy_icon()),
        ("paste", paste_icon()),
        ("save", floppy()),
        ("build", vec![
            line(&[(14.5, 9.0), (4.5, 19.0)], 3.0),
            poly(&[(11.9, 3.2), (20.3, 11.6), (17.1, 14.8), (8.7, 6.4)]),
        ]),
        ("import", tray(false)),
        ("check", vec![line(&[(4.5, 12.5), (9.5, 17.5), (19.5, 6.5)], 3.2)]),
        ("alert", vec![line(&[(12.0, 4.0), (12.0, 14.5)], 3.2), Shape::Poly(full_circle(12.0, 19.0, 2.0))]),
        ("info", vec![line(&[(12.0, 10.5), (12.0, 20.0)], 3.0), Shape::Poly(full_circle(12.0, 5.5, 2.0))]),
        ("fold-open", vec![poly(&[(6.5, 9.0), (17.5, 9.0), (12.0, 15.5)])]),
        ("fold-closed", vec![poly(&[(9.0, 6.5), (15.5, 12.0), (9.0, 17.5)])]),
        ("export", tray(true)),
    ]
}

/// Even-odd point-in-polygon test.
pub fn inside_poly(pts: &[Pt], x: f64, y: f64) -> bool {
    let mut c = false;
    let n = pts.len();
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        if (y1 > y) != (y2 > y) && x < x1 + (y - y1) * (x2 - x1) / (y2 - y1) {
            c = !c;
        }
    }
    c
}

/// Whether (x, y) is within half of `w` of the polyline.
pub fn near_line(pts: &[Pt], w: f64, x: f64, y: f64) -> bool {
    let r2 = (w / 2.0) * (w / 2.0);
    pts.windows(2).any(|seg| {
        let ((x1, y1), (x2, y2)) = (seg[0], seg[1]);
        let (mut dx, dy) = (x2 - x1, y2 - y1);
        if dx == 0.0 && dy == 0.0 {
            dx = 1e-9; // a repeated point: the segment is a dot
        }
        let t = (((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (px, py) = (x1 + t * dx - x, y1 + t * dy - y);
        px * px + py * py <= r2
    })
}

pub fn inside_ellipse(cx: f64, cy: f64, rx: f64, ry: f64, angle: f64, x: f64, y: f64) -> Result<bool, Error> {
    if rx == 0.0 || ry == 0.0 {
        return msg("float division by zero");
    }
    let (s, c) = angle.to_radians().sin_cos();
    let (dx, dy) = (x - cx, y - cy);
    let u = dx * c + dy * s;
    let v = -dx * s + dy * c;
    Ok((u / rx) * (u / rx) + (v / ry) * (v / ry) <= 1.0)
}

pub fn hit(shape: &Shape, x: f64, y: f64) -> Result<bool, Error> {
    match shape {
        Shape::Poly(p) => Ok(inside_poly(p, x, y)),
        Shape::Line(p, w) => Ok(near_line(p, *w, x, y)),
        Shape::Ellipse { cx, cy, rx, ry, angle } => inside_ellipse(*cx, *cy, *rx, *ry, *angle, x, y),
    }
}

/// The shape's bounding box as (x0, y0, x1, y1), padded by half the line width.
pub fn bbox(shape: &Shape) -> (f64, f64, f64, f64) {
    let (pts, pad) = match shape {
        Shape::Ellipse { cx, cy, rx, ry, .. } => {
            let r = rx.max(*ry);
            return (cx - r, cy - r, cx + r, cy + r);
        }
        Shape::Poly(p) => (p, 0.0),
        Shape::Line(p, w) => (p, w / 2.0),
    };
    let fold = |f: fn(f64, f64) -> f64, init: f64, g: fn(&Pt) -> f64| pts.iter().map(g).fold(init, f);
    (
        fold(f64::min, f64::INFINITY, |p| p.0) - pad,
        fold(f64::min, f64::INFINITY, |p| p.1) - pad,
        fold(f64::max, f64::NEG_INFINITY, |p| p.0) + pad,
        fold(f64::max, f64::NEG_INFINITY, |p| p.1) + pad,
    )
}
