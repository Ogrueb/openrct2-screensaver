//! Sampling a colour function into pixel rows, and cutting rows into pieces.

use crate::moulding::Rgba;
use crate::num::{clamp_byte, round, span};
use crate::png::{Image, Pixel};

pub const SAMPLES: usize = 4;

fn px(v: f64) -> u8 {
    clamp_byte(round(v))
}

/// A `size` x `size` game px sample of `f(x, y, w, h)` (`None`: transparent) at a scale, supersampled 4 x 4.
pub fn render_with(f: impl Fn(f64, f64, f64, f64) -> Option<Rgba>, size: f64, scale: f64) -> Image {
    let n = round(size * scale).max(0) as usize;
    let unit = size / n as f64;
    let at = |q: usize, s: usize| (q as f64 + (s as f64 + 0.5) / SAMPLES as f64) * unit;
    (0..n)
        .map(|py| {
            (0..n)
                .map(|qx| {
                    let mut acc = [0.0f64; 4];
                    for sy in 0..SAMPLES {
                        for sx in 0..SAMPLES {
                            if let Some(c) = f(at(qx, sx), at(py, sy), size, size) {
                                for i in 0..3 {
                                    acc[i] += c[i] * c[3];
                                }
                                acc[3] += c[3];
                            }
                        }
                    }
                    let alpha = acc[3] / (SAMPLES * SAMPLES) as f64;
                    if alpha > 0.0 {
                        [px(acc[0] / acc[3]), px(acc[1] / acc[3]), px(acc[2] / acc[3]), px(255.0 * alpha)]
                    } else {
                        [0, 0, 0, 0]
                    }
                })
                .collect()
        })
        .collect()
}

/// A w x h game px texture of `f(x, y)` at a scale, averaging `samples` x `samples` points per pixel.
pub fn texture(f: impl Fn(f64, f64) -> Rgba, w: f64, h: f64, scale: f64, samples: usize) -> Image {
    let (pw, ph) = (round(w * scale).max(0) as usize, round(h * scale).max(0) as usize);
    let s = samples as f64;
    let n = (samples * samples) as f64;
    (0..ph)
        .map(|py| {
            (0..pw)
                .map(|qx| {
                    let mut acc = [0.0f64; 4];
                    for sy in 0..samples {
                        for sx in 0..samples {
                            let c = f((qx as f64 + (sx as f64 + 0.5) / s) * w / pw as f64, (py as f64 + (sy as f64 + 0.5) / s) * h / ph as f64);
                            for i in 0..4 {
                                acc[i] += c[i];
                            }
                        }
                    }
                    [px(acc[0] / n), px(acc[1] / n), px(acc[2] / n), px(255.0 * acc[3] / n)]
                })
                .collect()
        })
        .collect()
}

pub fn mirror(rows: &[Vec<Pixel>], flip_x: bool, flip_y: bool) -> Image {
    let mut out: Image = rows
        .iter()
        .map(|r| if flip_x { r.iter().rev().copied().collect() } else { r.clone() })
        .collect();
    if flip_y {
        out.reverse();
    }
    out
}

/// `rows[y0:y1]` with each row `[x0:x1]`.
pub fn crop(rows: &[Vec<Pixel>], x0: usize, y0: usize, x1: usize, y1: usize) -> Image {
    rows[span(rows.len(), y0, y1)].iter().map(|r| r[span(r.len(), x0, x1)].to_vec()).collect()
}

/// The eight pieces of a frame sample (corners `thick` square, edge tiles up to `edge`), in name order.
pub fn cut_frame(rows: &[Vec<Pixel>], thick: f64, tile: f64, scale: f64) -> [(&'static str, Image); 8] {
    let t = round(thick * scale).max(0) as usize;
    let e = round((thick + tile) * scale).max(0) as usize;
    let end = rows.len();
    [
        ("tl", crop(rows, 0, 0, t, t)),
        ("tr", crop(rows, e, 0, end, t)),
        ("bl", crop(rows, 0, e, t, end)),
        ("br", crop(rows, e, e, end, end)),
        ("t", crop(rows, t, 0, e, t)),
        ("b", crop(rows, t, e, e, end)),
        ("l", crop(rows, 0, t, t, e)),
        ("r", crop(rows, e, t, end, e)),
    ]
}
