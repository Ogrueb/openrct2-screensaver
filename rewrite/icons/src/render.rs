use crate::round_half_even;
use crate::shapes::{bbox, hit, icons, Shape};

const GAME_SIZES: [f64; 3] = [20.0, 24.0, 34.0];
const SCALES: [f64; 8] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
const SAMPLES: usize = 4;
const COLOUR: [u8; 3] = [255, 255, 255];

/// The pixel sizes every icon is drawn at, ascending.
pub fn sizes() -> Vec<u32> {
    let mut v: Vec<u32> = GAME_SIZES
        .iter()
        .flat_map(|g| SCALES.iter().map(move |s| round_half_even(g * s) as u32))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Rows of RGBA pixels of `shapes` supersampled 4x4 at `size` pixels square.
pub fn render(shapes: &[Shape], size: u32) -> Vec<Vec<u8>> {
    let unit = 24.0 / f64::from(size);
    let boxes: Vec<_> = shapes.iter().map(bbox).collect();
    let samples = SAMPLES as f64;
    (0..size)
        .map(|py| {
            let mut row = Vec::with_capacity(size as usize * 4);
            for px in 0..size {
                let mut covered = 0u32;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let x = (f64::from(px) + (sx as f64 + 0.5) / samples) * unit;
                        let y = (f64::from(py) + (sy as f64 + 0.5) / samples) * unit;
                        let inside = shapes.iter().zip(&boxes).any(|(s, &(x0, y0, x1, y1))| {
                            x0 <= x && x <= x1 && y0 <= y && y <= y1 && hit(s, x, y).unwrap_or(false)
                        });
                        if inside {
                            covered += 1;
                        }
                    }
                }
                let alpha = round_half_even(255.0 * f64::from(covered) / (samples * samples)) as u8;
                row.extend_from_slice(&COLOUR);
                row.push(alpha);
            }
            row
        })
        .collect()
}

/// Every icon's name with its PNG at `size`.
pub fn all_icons(size: u32) -> Vec<(&'static str, Vec<u8>)> {
    icons()
        .into_iter()
        .map(|(name, shapes)| (name, crate::png::encode(&render(&shapes, size), size, 4)))
        .collect()
}
