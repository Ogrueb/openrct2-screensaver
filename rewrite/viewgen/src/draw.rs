//! The flat drawing of a park's points of interest and districts, written as a PNG.

use std::collections::{HashMap, HashSet};
use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use spots::bounds::Bounds;
use spots::scene::Map;

use crate::points::{Kind, Point};

const SCALE_PX: i64 = 900;
const COLOURS: [(u8, u8, u8); 10] = [
    (230, 90, 60),
    (70, 160, 230),
    (90, 200, 90),
    (240, 190, 50),
    (200, 100, 220),
    (80, 210, 200),
    (240, 130, 190),
    (160, 160, 90),
    (120, 120, 240),
    (220, 150, 90),
];
const BACKGROUND: [u8; 3] = [24, 24, 28];

/// 3x5 digits for labels, rows top to bottom.
fn glyph(ch: char) -> Option<[&'static str; 5]> {
    Some(match ch {
        '0' => ["111", "101", "101", "101", "111"],
        '1' => ["010", "110", "010", "010", "111"],
        '2' => ["111", "001", "111", "100", "111"],
        '3' => ["111", "001", "111", "001", "111"],
        '4' => ["101", "101", "111", "001", "001"],
        '5' => ["111", "100", "111", "001", "111"],
        '6' => ["111", "100", "111", "101", "111"],
        '7' => ["111", "001", "010", "010", "010"],
        '8' => ["111", "101", "111", "101", "111"],
        '9' => ["111", "101", "111", "001", "111"],
        _ => return None,
    })
}

/// An RGB raster.
pub struct Image {
    pub w: i64,
    pub h: i64,
    px: Vec<u8>,
}

type Rgb = [u8; 3];

impl Image {
    pub fn new(w: i64, h: i64) -> Image {
        let cells = usize::try_from(w * h).unwrap_or(0);
        Image { w, h, px: BACKGROUND.iter().copied().cycle().take(cells * 3).collect() }
    }

    fn put(&mut self, x: i64, y: i64, c: Rgb, alpha: f64) {
        if 0 <= x && x < self.w && 0 <= y && y < self.h {
            let i = ((y * self.w + x) * 3) as usize;
            if alpha >= 1.0 {
                self.px[i..i + 3].copy_from_slice(&c);
            } else {
                for (cell, &channel) in self.px[i..i + 3].iter_mut().zip(&c) {
                    // a blend rounds halves to even
                    *cell = (f64::from(*cell) * (1.0 - alpha) + f64::from(channel) * alpha).round_ties_even() as u8;
                }
            }
        }
    }

    pub fn rect(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, c: Rgb, alpha: f64) {
        for y in y0 as i64..y1 as i64 {
            for x in x0 as i64..x1 as i64 {
                self.put(x, y, c, alpha);
            }
        }
    }

    fn disc(&mut self, cx: f64, cy: f64, r: f64, c: Rgb, alpha: f64) {
        for y in (cy - r) as i64..=(cy + r) as i64 {
            for x in (cx - r) as i64..=(cx + r) as i64 {
                if (x as f64 - cx).powi(2) + (y as f64 - cy).powi(2) <= r * r {
                    self.put(x, y, c, alpha);
                }
            }
        }
    }

    fn ring(&mut self, cx: f64, cy: f64, r: f64, c: Rgb) {
        let width = 1.5;
        for y in (cy - r - 1.0) as i64..(cy + r) as i64 + 2 {
            for x in (cx - r - 1.0) as i64..(cx + r) as i64 + 2 {
                if ((x as f64 - cx).hypot(y as f64 - cy) - r).abs() <= width / 2.0 {
                    self.put(x, y, c, 1.0);
                }
            }
        }
    }

    pub fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, c: Rgb, width: i64) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()) as i64 + 1;
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            for dy in -(width / 2)..width - width / 2 {
                for dx in -(width / 2)..width - width / 2 {
                    self.put(x as i64 + dx, y as i64 + dy, c, 1.0);
                }
            }
        }
    }

    fn text(&mut self, mut x: i64, y: i64, s: &str, c: Rgb, scale: i64) {
        for ch in s.chars() {
            if let Some(rows) = glyph(ch) {
                for (r, row) in rows.iter().enumerate() {
                    for (k, bit) in row.chars().enumerate() {
                        if bit == '1' {
                            let (r, k) = (r as i64, k as i64);
                            self.rect((x + k * scale) as f64, (y + r * scale) as f64, (x + (k + 1) * scale) as f64, (y + (r + 1) * scale) as f64, c, 1.0);
                        }
                    }
                }
            }
            x += 4 * scale;
        }
    }

    /// The image as PNG bytes.
    pub fn png(&self) -> std::io::Result<Vec<u8>> {
        fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(tag);
            out.extend(data);
            let mut crc = Crc::new();
            crc.update(tag);
            crc.update(data);
            out.extend(crc.sum().to_be_bytes());
        }
        let stride = self.w as usize * 3;
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        for row in self.px.chunks(stride.max(1)) {
            encoder.write_all(&[0])?;
            encoder.write_all(row)?;
        }
        let mut header = Vec::new();
        header.extend((self.w as u32).to_be_bytes());
        header.extend((self.h as u32).to_be_bytes());
        header.extend([8, 2, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut out, b"IHDR", &header);
        chunk(&mut out, b"IDAT", &encoder.finish()?);
        chunk(&mut out, b"IEND", &[]);
        Ok(out)
    }
}

fn colour_of(k: usize) -> Rgb {
    let (r, g, b) = COLOURS[k % COLOURS.len()];
    [r, g, b]
}

/// Draws the content box top-down: its tiles shaded by element count and tinted by district, each point of
/// interest a disc sized by score in its district's colour (towers with a white ring, animations with a white dot),
/// each district numbered, the overview's centre marked. Returns the image.
pub fn draw(bounds: &Bounds, map: &Map, detailed: &[usize], points: &[Point], groups: &[Vec<usize>], tile_district: &[((i64, i64), usize)]) -> Image {
    let (w_tiles, h_tiles) = (bounds.x1 - bounds.x0 + 1, bounds.y1 - bounds.y0 + 1);
    let margin = 4;
    let s = 2.max(SCALE_PX / (w_tiles.max(h_tiles) + 2 * margin));
    let mut img = Image::new((w_tiles + 2 * margin) * s, (h_tiles + 2 * margin) * s);
    let px = |x: f64, y: f64| ((x - bounds.x0 as f64 + margin as f64) * s as f64, (y - bounds.y0 as f64 + margin as f64) * s as f64);
    let mut counts: Vec<usize> = map.tiles.iter().map(|t| t.elements.len()).collect();
    counts.sort_unstable();
    let cap = if counts.is_empty() { 1 } else { counts[(counts.len() as f64 * 0.95) as usize] };
    let built: HashSet<(i64, i64)> = detailed.iter().map(|&t| (map.tiles[t].x, map.tiles[t].y)).collect();
    let district_at: HashMap<(i64, i64), usize> = tile_district.iter().copied().collect();
    for tile in &map.tiles {
        let (x0, y0) = px(tile.x as f64, tile.y as f64);
        if !(0.0 <= x0 && x0 < img.w as f64 && 0.0 <= y0 && y0 < img.h as f64) {
            continue;
        }
        let shade = 50.0 + 170.0 * (tile.elements.len() as f64 / cap as f64).min(1.0);
        let mut c = [shade; 3];
        if let Some(&k) = district_at.get(&(tile.x, tile.y)).filter(|_| built.contains(&(tile.x, tile.y))) {
            let tint = colour_of(k);
            for i in 0..3 {
                c[i] = shade * 0.55 + f64::from(tint[i]) * 0.45 * (shade / 220.0);
            }
        }
        img.rect(x0, y0, x0 + s as f64, y0 + s as f64, c.map(|v| v as u8), 1.0);
    }
    let (x0, y0) = px(bounds.x0 as f64, bounds.y0 as f64);
    let (x1, y1) = px((bounds.x1 + 1) as f64, (bounds.y1 + 1) as f64);
    for (ax, ay, bx, by) in [(x0, y0, x1, y0), (x1, y0, x1, y1), (x1, y1, x0, y1), (x0, y1, x0, y0)] {
        img.line(ax, ay, bx, by, [90, 90, 100], 1);
    }
    let group_of: HashMap<usize, usize> = groups.iter().enumerate().flat_map(|(k, g)| g.iter().map(move |&i| (i, k))).collect();
    for (i, p) in points.iter().enumerate() {
        let c = group_of.get(&i).map_or([200, 200, 200], |&k| colour_of(k));
        let (cx, cy) = px(p.x as f64 + 0.5, p.y as f64 + 0.5);
        let r = (s.min(10) as f64) * (0.6 + 1.6 * p.score.min(1.0));
        img.disc(cx, cy, r, c, 0.85);
        img.ring(cx, cy, r, if p.kind == Kind::Tower { [255, 255, 255] } else { [20, 20, 20] });
        if p.kind == Kind::Animation {
            img.disc(cx, cy, r / 3.0, [255, 255, 255], 1.0);
        }
    }
    for (k, g) in groups.iter().enumerate() {
        let c = colour_of(k);
        let n = g.len() as f64;
        let cx = g.iter().map(|&i| points[i].x).sum::<i64>() as f64 / n + 0.5;
        let cy = g.iter().map(|&i| points[i].y).sum::<i64>() as f64 / n + 0.5;
        let (lx, ly) = px(cx, cy);
        let label = (k + 1).to_string();
        img.rect(lx - 4.0, ly - 4.0, lx + (4 * 3 * label.len()) as f64 + 2.0, ly + 5.0 * 3.0 + 4.0, [0, 0, 0], 0.6);
        img.text(lx as i64, ly as i64, &label, c, 3);
    }
    let (ox, oy) = px(bounds.cx, bounds.cy);
    img.line(ox - 8.0, oy, ox + 8.0, oy, [255, 255, 255], 2);
    img.line(ox, oy - 8.0, ox, oy + 8.0, [255, 255, 255], 2);
    img
}
