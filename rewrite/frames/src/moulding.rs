//! The caption frame's moulding: a height field per style, shaded by its slope.

use crate::num::{fsum, pymod};
use std::f64::consts::PI;

pub type Rgb = [f64; 3];
pub type Rgba = [f64; 4];
pub type Stops = [(f64, [f64; 3])];

pub const THICK: f64 = 14.0;
pub const TILE: f64 = 16.0;
const BEAD: f64 = 4.0;
const LIGHT: [f64; 3] = [-0.55, -0.6, 0.58];
const ROPE_PITCH: f64 = 4.0;
const ROPE_SLANT: f64 = 0.5;
const DEBOSS_IN: f64 = 2.0;
const DEBOSS_OUT: f64 = 12.0;
const DEBOSS: f64 = 0.9;

macro_rules! stops {
    ($(($b:expr, ($r:expr, $g:expr, $bl:expr))),* $(,)?) => {
        [$(($b, [$r as f64, $g as f64, $bl as f64])),*]
    };
}

pub static RAMP: [(f64, Rgb); 6] = stops![(0.0, (46, 28, 4)), (0.3, (112, 76, 18)), (0.55, (176, 132, 40)),
    (0.75, (226, 184, 82)), (0.9, (248, 222, 140)), (1.0, (255, 248, 210))];
static AMBER: [(f64, Rgb); 6] = stops![(0.0, (34, 10, 0)), (0.3, (90, 32, 2)), (0.55, (146, 64, 8)),
    (0.75, (188, 100, 20)), (0.9, (222, 146, 52)), (1.0, (246, 196, 120))];
static SILVER: [(f64, Rgb); 6] = stops![(0.0, (30, 32, 36)), (0.3, (88, 92, 100)), (0.55, (150, 155, 164)),
    (0.75, (200, 204, 212)), (0.9, (232, 234, 240)), (1.0, (255, 255, 255))];
static PEWTER: [(f64, Rgb); 6] = stops![(0.0, (20, 22, 28)), (0.3, (60, 64, 74)), (0.55, (100, 106, 118)),
    (0.75, (140, 146, 158)), (0.9, (180, 186, 196)), (1.0, (220, 224, 232))];
static WALNUT: [(f64, Rgb); 6] = stops![(0.0, (28, 14, 4)), (0.3, (74, 40, 16)), (0.55, (120, 70, 32)),
    (0.75, (160, 100, 50)), (0.9, (196, 136, 78)), (1.0, (226, 176, 120))];
static EBONY: [(f64, Rgb); 6] = stops![(0.0, (16, 8, 2)), (0.3, (44, 22, 8)), (0.55, (72, 40, 16)),
    (0.75, (100, 58, 26)), (0.9, (130, 82, 42)), (1.0, (170, 116, 66))];

/// A colour for a brightness 0-1, interpolated along the stops.
pub fn ramp(b: f64, stops: &Stops) -> Rgb {
    let b = b.clamp(0.0, 1.0);
    for pair in stops.windows(2) {
        let ((b0, c0), (b1, c1)) = (pair[0], pair[1]);
        if b <= b1 {
            let t = (b - b0) / (b1 - b0);
            return [0, 1, 2].map(|i| c0[i] + (c1[i] - c0[i]) * t);
        }
    }
    stops.last().map_or([0.0; 3], |s| s.1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Carving {
    Beads,
    Rinceau,
    Rope,
}

/// One frame style: its colour ramps, glint, grain and carving.
pub struct Style {
    pub name: &'static str,
    ramp: &'static Stops,
    band: &'static Stops,
    glint: f64,
    grain: f64,
    carving: Carving,
}

pub static STYLES: [Style; 3] = [
    Style { name: "gold", ramp: &RAMP, band: &AMBER, glint: 0.35, grain: 0.0, carving: Carving::Beads },
    Style { name: "silver", ramp: &SILVER, band: &PEWTER, glint: 0.45, grain: 0.0, carving: Carving::Rinceau },
    Style { name: "wood", ramp: &WALNUT, band: &EBONY, glint: 0.1, grain: 0.18, carving: Carving::Rope },
];

fn profile(d: f64) -> f64 {
    if d < 1.0 {
        0.2 * d
    } else if d < 5.0 {
        0.2 + 1.6 * (PI * (d - 1.0) / 4.0).sin() + 0.3 * (d - 1.0) / 4.0
    } else if d < 9.0 {
        0.5
    } else if d < 12.0 {
        0.5 - 0.6 * (PI * (d - 9.0) / 3.0).sin()
    } else if d < 13.0 {
        0.5 + 0.9 * (PI * (d - 12.0)).sin()
    } else {
        -0.4 * (d - 13.0)
    }
}

fn bead(d: f64, t: f64) -> f64 {
    let u = pymod(t - THICK, BEAD) - BEAD / 2.0;
    let v = d - 7.0;
    let r2 = 1.45f64.powi(2) - u * u - v * v;
    if r2 > 0.0 {
        r2.sqrt() * 0.8
    } else {
        0.0
    }
}

fn cushion(d: f64) -> f64 {
    if d < 1.0 {
        0.2 * d
    } else if d < 12.6 {
        0.2 + 1.5 * (PI * (d - 1.0) / 11.6).sin().powf(0.55)
    } else if d < 13.0 {
        0.2
    } else {
        -0.4 * (d - 13.0)
    }
}

/// A carving drawn as strokes into a height map over one tile-long repeat of a band, wrapping along it.
struct Relief {
    len: f64,
    band: f64,
    w: usize,
    h: usize,
    m: Vec<Vec<f64>>,
}

const RES: f64 = 8.0;

impl Relief {
    fn new(len: f64, band: f64) -> Self {
        let (w, h) = ((len * RES) as usize, (band * RES) as usize);
        Relief { len, band, w, h, m: vec![vec![0.0; w]; h] }
    }

    fn stamp(&mut self, x: f64, y: f64, r: f64, hgt: f64) {
        let lo = ((y - r) * RES) as i64;
        let hi = ((y + r) * RES) as i64 + 2;
        for iy in lo.max(0)..hi.min(self.h as i64) {
            for ix in ((x - r) * RES) as i64..((x + r) * RES) as i64 + 2 {
                let q = (((ix as f64) + 0.5) / RES - x).hypot(((iy as f64) + 0.5) / RES - y) / r;
                if q < 1.0 {
                    let j = ix.rem_euclid(self.w as i64) as usize;
                    let cell = &mut self.m[iy as usize][j];
                    *cell = cell.max(hgt * (1.0 - q * q).sqrt());
                }
            }
        }
    }

    fn stroke(&mut self, pts: &[(f64, f64)], r0: f64, r1: f64, hgt: f64) {
        for (i, pair) in pts.windows(2).enumerate() {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            let steps = (((x1 - x0).hypot(y1 - y0) * RES / 2.0) as i64).max(1);
            for k in 0..=steps {
                let f = (i as f64 + k as f64 / steps as f64) / (pts.len() - 1) as f64;
                let r = r0 + (r1 - r0) * f;
                let (k, s) = (k as f64, steps as f64);
                self.stamp(x0 + (x1 - x0) * k / s, y0 + (y1 - y0) * k / s, r, hgt * (0.6 + 0.4 * r / r0));
            }
        }
    }

    fn at(&self, u: f64, v: f64) -> f64 {
        let x = pymod(u, self.len) * RES - 0.5;
        let y = v * self.band * RES - 0.5;
        let x0 = x.floor();
        let y0 = y.floor().min(self.h as f64 - 2.0).max(0.0);
        let (fx, fy) = (x - x0, (y - y0).clamp(0.0, 1.0));
        let (xi, yi) = (x0 as i64, y0 as usize);
        let g = |i: i64, j: usize| self.m[j][i.rem_euclid(self.w as i64) as usize];
        let top = g(xi, yi) + (g(xi + 1, yi) - g(xi, yi)) * fx;
        let bottom = g(xi, yi + 1) + (g(xi + 1, yi + 1) - g(xi, yi + 1)) * fx;
        top + (bottom - top) * fy
    }
}

fn spiral(cx: f64, cy: f64, r: f64, a0: f64, turns: f64, sign: f64) -> Vec<(f64, f64)> {
    let n = (40.0 * turns) as usize;
    (0..=n)
        .map(|i| {
            let (i, n) = (i as f64, n as f64);
            let rad = r * (1.0 - 0.85 * i / n);
            let a = a0 + sign * 2.0 * PI * turns * i / n;
            (cx + rad * a.cos(), cy + rad * a.sin())
        })
        .collect()
}

fn scrolls(rel: &mut Relief, (cx, cy): (f64, f64), r: f64, a0: f64, sign: f64, depth: u32, hgt: f64) {
    let pts = spiral(cx, cy, r, a0, 1.15, sign);
    rel.stroke(&pts, (r * 0.16).max(0.22), 0.15, hgt);
    if depth > 0 {
        let k = pts.len() / 5;
        let ((x, y), (x2, y2)) = (pts[k], pts[k + 1]);
        let ang = (y2 - y).atan2(x2 - x) - sign * PI / 2.0;
        let r2 = r * 0.48;
        scrolls(rel, (x + r2 * ang.cos(), y + r2 * ang.sin()), r2, ang + PI, -sign, depth - 1, hgt * 0.85);
    }
}

fn rinceau_relief() -> Relief {
    let b = DEBOSS_OUT - DEBOSS_IN;
    let mut rel = Relief::new(TILE, b);
    let stem: Vec<(f64, f64)> = (0..=(TILE as usize) * 8)
        .map(|i| {
            let i = i as f64;
            (i / 8.0, b / 2.0 + 0.26 * b * (2.0 * PI * i / 8.0 / TILE).sin())
        })
        .collect();
    rel.stroke(&stem, 0.4, 0.4, 0.75);
    for (k, sign) in [(0.0, 1.0f64), (1.0, -1.0)] {
        scrolls(&mut rel, (TILE / 4.0 + k * TILE / 2.0, b / 2.0 - sign * 0.06 * b), 0.38 * b, -sign * PI / 2.0, sign, 2, 0.9);
    }
    rel
}

/// A style's moulding, ready to shade; silver carries its rinceau relief.
pub struct Moulding<'a> {
    style: &'a Style,
    rinceau: Option<Relief>,
}

impl<'a> Moulding<'a> {
    pub fn new(style: &'a Style) -> Self {
        let rinceau = (style.carving == Carving::Rinceau).then(rinceau_relief);
        Moulding { style, rinceau }
    }

    /// Height at (x, y) game px in a w x h frame (`None` off the moulding), and whether it is in the band colour.
    fn carved(&self, x: f64, y: f64, w: f64, h: f64) -> Option<(f64, bool)> {
        let sides = [(x, y), (w - x, y), (y, x), (h - y, x)];
        let (d, t) = first_min(&sides);
        if d >= THICK {
            return None;
        }
        let band = (5.0..9.0).contains(&d);
        match self.style.carving {
            Carving::Beads => Some((profile(d) + bead(d, t), band)),
            Carving::Rope => {
                if !band {
                    return Some((profile(d), false));
                }
                let (ex, ey) = (x.min(w - x), y.min(h - y));
                if (5.0..9.0).contains(&ex) && (5.0..9.0).contains(&ey) {
                    let q = (ex - 7.0).hypot(ey - 7.0) / 2.3;
                    let boss = if q < 1.0 { (1.0 - q * q).sqrt() * 1.2 } else { -0.1 };
                    return Some((profile(d) + boss, true));
                }
                // Clockwise along the frame, so the strands lean the same way on every side.
                let along = if d == y {
                    x
                } else if d == w - x {
                    y
                } else if d == h - y {
                    -x
                } else {
                    -y
                };
                let v = (d - 5.0) / 4.0;
                let base = (1.0 - (2.0 * v - 1.0).powi(2)).max(0.0).sqrt() * 1.1;
                let strand = 0.5 + 0.5 * (2.0 * PI * (along + ROPE_SLANT * (d - 5.0)) / ROPE_PITCH).cos();
                Some((profile(d) + base * (0.45 + 0.55 * strand.powf(0.6)), true))
            }
            Carving::Rinceau => {
                let mut recess = 0.0f64;
                let clockwise = [(x, h - y), (w - x, y), (y, x), (h - y, w - x)];
                let in_corner = x.min(w - x) < THICK && y.min(h - y) < THICK;
                for (k, &(dd, tt)) in clockwise.iter().enumerate() {
                    if (DEBOSS_IN..DEBOSS_OUT).contains(&dd) && dd < THICK && (dd == d || in_corner) {
                        let length = if k < 2 { h } else { w };
                        // One period is squeezed into THICK inside the corner squares, so each line keeps its phase.
                        let u = if tt < THICK {
                            (tt - THICK) * TILE / THICK
                        } else if tt > length - THICK {
                            (length - 2.0 * THICK) + (tt - (length - THICK)) * TILE / THICK
                        } else {
                            tt - THICK
                        };
                        let rel = self.rinceau.as_ref()?;
                        recess = recess.max(rel.at(u, (dd - DEBOSS_IN) / (DEBOSS_OUT - DEBOSS_IN)));
                    }
                }
                Some((cushion(d) - DEBOSS * recess, recess > 0.25))
            }
        }
    }

    fn height(&self, x: f64, y: f64, w: f64, h: f64) -> Option<f64> {
        self.carved(x, y, w, h).map(|c| c.0)
    }

    /// The colour (r, g, b, alpha) at (x, y) game px in a w x h frame, `None` off the moulding.
    pub fn shade(&self, x: f64, y: f64, w: f64, h: f64) -> Option<Rgba> {
        const EPS: f64 = 0.05;
        let (z, band) = self.carved(x, y, w, h)?;
        let slope = |a: Option<f64>, b: Option<f64>| (a.unwrap_or(z) - b.unwrap_or(z)) / (2.0 * EPS);
        let dx = slope(self.height(x + EPS, y, w, h), self.height(x - EPS, y, w, h));
        let dy = slope(self.height(x, y + EPS, w, h), self.height(x, y - EPS, w, h));
        let n = [-dx, -dy, 1.0];
        let length = fsum(n.iter().map(|c| c * c)).sqrt();
        let ll = fsum(LIGHT.iter().map(|c| c * c)).sqrt();
        let lambert = fsum(n.iter().zip(LIGHT).map(|(a, b)| a * b)) / (length * ll);
        let mut b = 0.12 + 0.78 * lambert.max(0.0);
        b += self.style.glint * (lambert - 0.88).max(0.0) / 0.12;
        let d = x.min(w - x).min(y).min(h - y);
        if self.style.grain != 0.0 {
            let sides = [(x, y), (w - x, y), (y, x), (h - y, x)];
            let (dd, t) = first_min(&sides);
            let g = (2.0 * PI * (dd * 0.55 + 0.35 * (2.0 * PI * t / TILE).sin())).sin();
            b *= 1.0 - self.style.grain * (0.5 + 0.5 * g).powf(3.0);
        }
        if d < 0.6 {
            b *= 0.35;
        }
        if d > THICK - 0.8 {
            return Some([0.0, 0.0, 0.0, 0.55]);
        }
        let c = ramp(b, if band { self.style.band } else { self.style.ramp });
        Some([c[0], c[1], c[2], 1.0])
    }
}

/// `min(items, key=first)`: the earliest of equal depths wins.
fn first_min(sides: &[(f64, f64)]) -> (f64, f64) {
    let mut best = sides[0];
    for &s in &sides[1..] {
        if s.0 < best.0 {
            best = s;
        }
    }
    best
}
