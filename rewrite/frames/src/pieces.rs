//! The textures and the Aero and Canvas pieces.

use crate::moulding::{Rgb, Rgba};
use crate::noise::{frac, slubs, Fractal, Periodic};
use crate::mt::Random;
use crate::num::{clamp_byte, pymod, round};
use crate::png::{Image, Pixel};
use std::f64::consts::PI;

pub const WOOD_LEN: f64 = 128.0;
pub const WOOD_H: f64 = 9.0;
const BEVEL: f64 = 3.0;
pub const VELVET_W: usize = 192;
pub const VELVET_H: usize = 96;
const VELVET_ALPHA: f64 = 0.94;
const VELVET_DEPTH: f64 = 0.13;
pub const VELVETS: [(&str, Rgb); 5] = [
    ("green", [30.0, 66.0, 50.0]),
    ("burgundy", [78.0, 16.0, 34.0]),
    ("navy", [26.0, 36.0, 78.0]),
    ("slate", [48.0, 56.0, 66.0]),
    ("ivory", [234.0, 226.0, 204.0]),
];
pub const AERO_TINTS: [(&str, Rgb); 5] = [
    ("green", [70.0, 150.0, 110.0]),
    ("burgundy", [170.0, 60.0, 90.0]),
    ("navy", [64.0, 132.0, 214.0]),
    ("slate", [110.0, 128.0, 148.0]),
    ("ivory", [214.0, 204.0, 172.0]),
];
const AERO_RIM: f64 = 7.0;
pub const AERO_RADIUS: f64 = 8.0;
pub const FROST_W: usize = 192;
pub const FROST_H: usize = 96;
const FROST_ALPHA: f64 = 0.80;
pub const GLOSS: f64 = 64.0;
pub const GALLERY: f64 = 10.0;
pub const CANVAS_W: usize = 192;
pub const CANVAS_H: usize = 96;
const THREAD: f64 = 2.0;
const WHITE: Rgb = [255.0, 255.0, 255.0];

pub fn mix(c: Rgb, d: Rgb, t: f64) -> Rgb {
    [0, 1, 2].map(|i| c[i] + (d[i] - c[i]) * t)
}

/// The dark wood-grain divider at (x, y) game px.
pub fn wood(fractal: &Fractal, x: f64, y: f64) -> Rgba {
    let u = pymod(x, WOOD_LEN) / WOOD_LEN;
    let turb = fractal.at(u, frac(y / WOOD_H * 0.25));
    let grain = 0.5 + 0.5 * (2.0 * PI * (1.6 * y / WOOD_H + 1.8 * turb + 0.4 * (2.0 * PI * u).sin())).sin();
    let knot = fractal.at(frac(u * 2.0), 0.5);
    let mut b = 0.2 + 0.55 * grain.powf(4.0) + 0.15 * knot;
    if y < BEVEL {
        b += 0.75 * (1.0 - y / BEVEL) + 0.15;
    } else if y > WOOD_H - BEVEL {
        b *= 0.15 + 0.6 * (WOOD_H - y) / BEVEL;
    }
    let c = mix([34.0, 18.0, 8.0], [112.0, 66.0, 32.0], b.min(1.0));
    [c[0], c[1], c[2], 1.0]
}

fn byte(v: f64) -> u8 {
    clamp_byte(round(v))
}

/// The velvet tiles for every colour at one scale each, from a generator shared by the scales.
pub fn velvet_tiles(fractal: &Fractal, rnd: &mut Random, scale: usize) -> Vec<(&'static str, Image)> {
    let (pw, ph) = (VELVET_W * scale, VELVET_H * scale);
    let mut field = Vec::with_capacity(ph);
    for py in 0..ph {
        let mut row = Vec::with_capacity(pw);
        for qx in 0..pw {
            let (u, v) = ((qx as f64 + 0.5) / pw as f64, (py as f64 + 0.5) / ph as f64);
            let f = fractal.at(u, frac(v + 0.5 * fractal.at(frac(u + 0.3), v)));
            let sheen = ((f - 0.2) / 0.6).clamp(0.0, 1.0);
            let sheen = sheen * sheen * (3.0 - 2.0 * sheen);
            row.push(2.0 * sheen - 1.0 + rnd.uniform(-0.3, 0.3));
        }
        field.push(row);
    }
    let alpha = clamp_byte(round(255.0 * VELVET_ALPHA));
    VELVETS
        .iter()
        .map(|&(name, base)| {
            let rows = field
                .iter()
                .map(|line| {
                    line.iter()
                        .map(|&k| {
                            let c = if k > 0.0 {
                                base.map(|b| b + (255.0 - b) * VELVET_DEPTH * 0.6 * k)
                            } else {
                                base.map(|b| b * (1.0 + VELVET_DEPTH * k))
                            };
                            [byte(c[0]), byte(c[1]), byte(c[2]), alpha]
                        })
                        .collect()
                })
                .collect();
            (name, rows)
        })
        .collect()
}

/// The glass's layers for a tint: rim, bright line, inner panel, its bevel (each a colour and an alpha).
#[derive(Debug, Clone, Copy)]
pub struct AeroColours {
    pub outline: (Rgb, f64),
    pub bright: (Rgb, f64),
    pub rim: (Rgb, f64),
    pub bevel: (Rgb, f64),
    pub inner: (Rgb, f64),
}

pub fn aero_colours(tint: Rgb) -> AeroColours {
    let rim = mix(tint, WHITE, 0.22);
    let inner = mix(rim, WHITE, 0.45);
    AeroColours {
        outline: ([20.0, 30.0, 50.0], 0.75),
        bright: (mix(rim, WHITE, 0.8), 0.9),
        rim: (rim, 0.74),
        bevel: (mix(inner, WHITE, 0.5), 0.85),
        inner: (inner, FROST_ALPHA),
    }
}

fn corner_depth(x: f64, y: f64) -> f64 {
    let r = AERO_RADIUS;
    let (cx, cy) = (x.max(r), y.max(r));
    if x < r && y < r {
        r - (x - cx).hypot(y - cy)
    } else {
        x.min(y)
    }
}

/// The top left corner's colour at (x, y) game px (the others are mirrored).
pub fn aero_corner(colours: &AeroColours, x: f64, y: f64) -> Option<Rgba> {
    let depth = corner_depth(x, y);
    if depth < 0.0 {
        return None;
    }
    let (c, a, glossy) = if depth < 1.0 {
        (colours.outline.0, colours.outline.1, false)
    } else if depth < 2.0 {
        (colours.bright.0, colours.bright.1, true)
    } else if depth < AERO_RIM {
        (colours.rim.0, colours.rim.1, true)
    } else if depth < AERO_RIM + 1.0 {
        (colours.bevel.0, colours.bevel.1, false)
    } else {
        (colours.inner.0, colours.inner.1, false)
    };
    let c = if glossy { mix(c, WHITE, 0.25) } else { c };
    Some([c[0], c[1], c[2], a])
}

/// A bottom corner (drawn as the top left one before mirroring): the same layers without the gloss.
pub fn aero_corner_plain(colours: &AeroColours, x: f64, y: f64) -> Option<Rgba> {
    let c = aero_corner(colours, x, y)?;
    let depth = corner_depth(x, y);
    if (1.0..AERO_RIM).contains(&depth) {
        let (rgb, a) = if depth < 2.0 { colours.bright } else { colours.rim };
        return Some([rgb[0], rgb[1], rgb[2], a]);
    }
    Some(c)
}

/// Aero's frost at one scale: a field of (mottle, sparkle) per pixel, then each tint's tile.
pub fn frost_tiles(scale: usize) -> Vec<(&'static str, Image)> {
    let big = Periodic::new(FROST_W / 24, FROST_H / 24, 21);
    let small = Periodic::new(FROST_W / 8, FROST_H / 8, 22);
    let mut rnd = Random::new(23);
    let (pw, ph) = (FROST_W * scale, FROST_H * scale);
    let mut field = Vec::with_capacity(ph);
    for py in 0..ph {
        let mut row = Vec::with_capacity(pw);
        for qx in 0..pw {
            let (u, v) = ((qx as f64 + 0.5) / pw as f64, (py as f64 + 0.5) / ph as f64);
            let f = 3.0 * (0.6 * big.at(u, v) + 0.4 * small.at(u, v) - 0.5);
            let sparkle = (rnd.gauss(0.0, 1.0) - 1.6).clamp(0.0, 2.4);
            row.push((f, sparkle));
        }
        field.push(row);
    }
    AERO_TINTS
        .iter()
        .map(|&(name, tint)| {
            let inner = aero_colours(tint).inner.0;
            let rows = field
                .iter()
                .map(|line| {
                    line.iter()
                        .map(|&(f, sparkle)| {
                            let c = |i: usize| byte(inner[i] * (1.0 + 0.07 * f) + 25.5 * sparkle);
                            [c(0), c(1), c(2), byte(255.0 * (FROST_ALPHA + 0.04 * f))]
                        })
                        .collect::<Vec<Pixel>>()
                })
                .collect();
            (name, rows)
        })
        .collect()
}

/// Aero's gloss over the box, x and y 0-1: white, in alpha.
pub fn gloss(x: f64, y: f64) -> Rgba {
    let shine = 0.46 + 0.06 * (PI * x).sin();
    let mut g = if y < shine { 0.30 - 0.18 * y / shine } else { 0.0 };
    g += 0.07 * ((-((x - y * 0.55 - 0.30) / 0.07).powi(2)).exp() + (-((x - y * 0.55 - 0.55) / 0.035).powi(2)).exp());
    [255.0, 255.0, 255.0, g.clamp(0.0, 1.0)]
}

/// The canvas style's black frame at (x, y) in a w x h sample, `None` off it.
pub fn gallery(x: f64, y: f64, w: f64, h: f64) -> Option<Rgba> {
    let sides = [(x, true), (w - x, false), (y, true), (h - y, false)];
    let mut best = sides[0];
    for &s in &sides[1..] {
        if s.0 < best.0 {
            best = s;
        }
    }
    let (d, lit) = best;
    if d >= GALLERY {
        return None;
    }
    let mut k = if lit { 1.25 } else { 0.8 };
    if d < 1.0 {
        k *= 0.4;
    } else if d < 2.0 && lit {
        return Some([96.0, 92.0, 86.0, 1.0]);
    }
    Some([30.0 * k, 28.0 * k, 26.0 * k, 1.0])
}

/// The linen: threads over and under, a little uneven, with faint mottling.
pub struct Linen {
    cols: Vec<f64>,
    rows: Vec<f64>,
    mottle: Periodic,
}

impl Default for Linen {
    fn default() -> Self {
        Linen {
            cols: slubs(CANVAS_W / THREAD as usize, 31),
            rows: slubs(CANVAS_H / THREAD as usize, 32),
            mottle: Periodic::new(CANVAS_W / 16, CANVAS_H / 16, 33),
        }
    }
}

impl Linen {
    pub fn at(&self, x: f64, y: f64) -> Rgba {
        let (cw, ch) = (CANVAS_W as f64, CANVAS_H as f64);
        let (u, v) = (pymod(x, cw) / cw, pymod(y, ch) / ch);
        let col = ((x / THREAD).floor() as i64).rem_euclid(self.cols.len() as i64) as usize;
        let row = ((y / THREAD).floor() as i64).rem_euclid(self.rows.len() as i64) as usize;
        let (fx, fy) = (pymod(x, THREAD) / THREAD, pymod(y, THREAD) / THREAD);
        let vthread = (PI * fx).sin().powf(0.7) * (1.0 + 0.08 * self.cols[col]);
        let hthread = (PI * fy).sin().powf(0.7) * (1.0 + 0.08 * self.rows[row]);
        let mut b = if (col + row).is_multiple_of(2) {
            0.55 + 0.45 * vthread * (0.75 + 0.25 * (PI * fy).sin())
        } else {
            0.55 + 0.45 * hthread * (0.75 + 0.25 * (PI * fx).sin())
        };
        b += 0.09 * (self.mottle.at(u, v) - 0.5);
        let c = mix([176.0, 160.0, 132.0], [232.0, 222.0, 200.0], b.clamp(0.0, 1.0));
        [c[0], c[1], c[2], 1.0]
    }
}
