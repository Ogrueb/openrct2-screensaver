use crate::shapes::{hit, rect, Pt, Shape};
use crate::{msg, Error};
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;

const GRID: f64 = 80.0;
pub const SIZE: usize = 68;

pub type Colour = (u8, u8, u8);

const OUTLINE: Colour = (35, 35, 23);
const BEZEL: Colour = (195, 195, 183);
const BEZEL_DARK: Colour = (131, 131, 111);
const BEZEL_LIGHT: Colour = (243, 243, 239);
const SKY_TOP: Colour = (47, 123, 215);
const SKY: Colour = (99, 151, 207);
const HILL: Colour = (63, 143, 39);
const HILL_DARK: Colour = (39, 107, 23);
const TRACK: Colour = (207, 35, 35);
const SUPPORT: Colour = (243, 243, 239);
const CAR: Colour = (255, 215, 23);
const STAND: Colour = (115, 115, 91);

/// A run of one palette index: row, first column, length, index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub y: i64,
    pub x: i64,
    pub length: i64,
    pub index: i64,
}

/// The palette: one RGB triple per entry (values as written in the header).
pub type Palette = Vec<[i64; 3]>;

fn poly(p: &[Pt]) -> Shape {
    Shape::Poly(p.to_vec())
}

/// The picture's layers, back to front.
pub fn layers() -> Vec<(Colour, Shape)> {
    let mut out = vec![
        (OUTLINE, rect(27.0, 60.0, 53.0, 66.0)),
        (OUTLINE, poly(&[(18.0, 76.0), (62.0, 76.0), (56.0, 66.0), (24.0, 66.0)])),
        (STAND, poly(&[(20.0, 75.0), (60.0, 75.0), (55.0, 67.0), (25.0, 67.0)])),
        (BEZEL_DARK, rect(30.0, 60.0, 50.0, 67.0)),
        (OUTLINE, rect(2.0, 6.0, 78.0, 62.0)),
        (BEZEL_LIGHT, rect(3.0, 7.0, 77.0, 61.0)),
        (BEZEL_DARK, rect(5.0, 9.0, 77.0, 61.0)),
        (BEZEL, rect(5.0, 9.0, 75.0, 59.0)),
        (OUTLINE, rect(9.0, 13.0, 71.0, 55.0)),
        (SKY_TOP, rect(10.0, 14.0, 70.0, 26.0)),
        (SKY, rect(10.0, 26.0, 70.0, 54.0)),
        (HILL_DARK, poly(&[(10.0, 54.0), (10.0, 42.0), (24.0, 37.0), (40.0, 43.0), (56.0, 38.0), (70.0, 41.0), (70.0, 54.0)])),
        (HILL, poly(&[(10.0, 54.0), (10.0, 47.0), (28.0, 43.0), (46.0, 47.0), (62.0, 44.0), (70.0, 46.0), (70.0, 54.0)])),
    ];
    for (x, top) in [(16.0, 40.0), (22.0, 30.0), (28.0, 24.0), (34.0, 32.0), (52.0, 36.0), (64.0, 42.0)] {
        out.push((SUPPORT, Shape::Line(vec![(x, top + 2.0), (x, 50.0)], 1.4)));
    }
    out.extend([
        (TRACK, Shape::Line(
            vec![(10.0, 46.0), (16.0, 40.0), (22.0, 30.0), (27.0, 23.0), (30.0, 22.0), (34.0, 28.0), (38.0, 38.0), (42.0, 44.0), (48.0, 44.0)],
            2.6,
        )),
        (TRACK, Shape::Ellipse { cx: 49.0, cy: 34.0, rx: 8.5, ry: 9.5, angle: 0.0 }),
        (SKY, Shape::Ellipse { cx: 49.0, cy: 34.0, rx: 6.2, ry: 7.2, angle: 0.0 }),
        (HILL_DARK, rect(42.0, 41.0, 56.0, 43.5)),
        (TRACK, Shape::Line(vec![(48.0, 44.0), (56.0, 43.0), (64.0, 40.0), (70.0, 39.0)], 2.6)),
        (CAR, rect(24.5, 22.0, 29.5, 25.5)),
        (OUTLINE, rect(24.5, 25.5, 29.5, 26.5)),
    ]);
    out
}

/// The picture rasterised on the `SIZE` grid; the last layer covering a pixel wins.
pub fn draw(shapes: &[(Colour, Shape)]) -> Vec<Vec<Option<Colour>>> {
    let mut pixels = vec![vec![None; SIZE]; SIZE];
    for (colour, shape) in shapes {
        for (y, row) in pixels.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                let gx = (x as f64 + 0.5) * GRID / SIZE as f64;
                let gy = (y as f64 + 0.5) * GRID / SIZE as f64;
                if hit(shape, gx, gy).unwrap_or(false) {
                    *cell = Some(*colour);
                }
            }
        }
    }
    pixels
}

/// The standard palette read from an engine tree's `ImageImporter.h`.
pub fn palette(engine: &Path) -> Result<Palette, Error> {
    let path = engine.join("src").join("openrct2").join("drawing").join("ImageImporter.h");
    let text = std::fs::read_to_string(path)?;
    let Some(at) = text.find("StandardPalette") else { return msg("substring not found") };
    let entry = Regex::new(r"\{\s*([0-9]+),\s*([0-9]+),\s*([0-9]+),\s*[0-9]+\s*\}").map_err(|e| Error::Msg(e.to_string()))?;
    let mut pal = Vec::new();
    for c in entry.captures_iter(&text[at..]).take(256) {
        let n = |i: usize| c[i].parse::<i64>().map_err(|e| Error::Msg(e.to_string()));
        // The entries are written blue, green, red, alpha.
        pal.push([n(3)?, n(2)?, n(1)?]);
    }
    Ok(pal)
}

/// The index in 10..230 whose colour is nearest (first of equals).
pub fn nearest(pal: &[[i64; 3]], colour: [i64; 3]) -> Result<usize, Error> {
    let mut best: Option<(i128, usize)> = None;
    for i in 10..230 {
        let Some(p) = pal.get(i) else { return msg("list index out of range") };
        let d: i128 = p.iter().zip(&colour).map(|(a, b)| i128::from(a - b) * i128::from(a - b)).sum();
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, i));
        }
    }
    best.map(|b| b.1).ok_or(Error::Msg("empty".into()))
}

/// Horizontal runs of equal colour, with colours snapped to the palette.
pub fn runs(pixels: &[Vec<Option<Colour>>], pal: &[[i64; 3]]) -> Result<Vec<Span>, Error> {
    let mut cache: HashMap<Colour, usize> = HashMap::new();
    let mut out = Vec::new();
    for (y, row) in pixels.iter().enumerate() {
        let mut x = 0;
        while x < SIZE.min(row.len()) {
            let Some(colour) = row[x] else {
                x += 1;
                continue;
            };
            let start = x;
            while x < SIZE.min(row.len()) && row[x] == Some(colour) {
                x += 1;
            }
            let index = match cache.get(&colour) {
                Some(&i) => i,
                None => {
                    let i = nearest(pal, [i64::from(colour.0), i64::from(colour.1), i64::from(colour.2)])?;
                    cache.insert(colour, i);
                    i
                }
            };
            out.push(Span { y: y as i64, x: start as i64, length: (x - start) as i64, index: index as i64 });
        }
    }
    Ok(out)
}

/// The runs moved so the picture's first row and column are 0.
pub fn trim(spans: &[Span]) -> Result<Vec<Span>, Error> {
    let (Some(y0), Some(x0)) = (spans.iter().map(|s| s.y).min(), spans.iter().map(|s| s.x).min()) else {
        return msg("min() arg is an empty sequence");
    };
    Ok(spans.iter().map(|s| Span { y: s.y - y0, x: s.x - x0, ..*s }).collect())
}

/// The picture's (width, height).
pub fn bbox(spans: &[Span]) -> Result<(i64, i64), Error> {
    let (Some(w), Some(h)) = (spans.iter().map(|s| s.x + s.length).max(), spans.iter().map(|s| s.y).max()) else {
        return msg("max() arg is an empty sequence");
    };
    Ok((w, h + 1))
}

/// The text of `MenuIcon.h`.
pub fn header(spans: &[Span]) -> Result<String, Error> {
    let (w, h) = bbox(spans)?;
    let mut lines: Vec<String> = [
        "// Generated by RCT Screensaver's tools/mkmenuicon.py: the main menu's Screensaver button",
        "// icon, a monitor showing a park, as runs of standard palette indices (y, x, length, index).",
        "",
        "#pragma once",
        "",
        "#include <cstdint>",
        "",
        "namespace OpenRCT2::Ui::Screensaver",
        "{",
        "    struct MenuIconRun",
        "    {",
        "        uint8_t y, x, length, index;",
        "    };",
        "",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    lines.push(format!("    constexpr int32_t kMenuIconWidth = {w};"));
    lines.push(format!("    constexpr int32_t kMenuIconHeight = {h};"));
    lines.push("    constexpr MenuIconRun kMenuIcon[] = {".to_string());
    for chunk in spans.chunks(6) {
        let items: Vec<String> =
            chunk.iter().map(|s| format!("{{ {}, {}, {}, {} }},", s.y, s.x, s.length, s.index)).collect();
        lines.push(format!("        {}", items.join(" ")));
    }
    lines.push("    };".to_string());
    lines.push("} // namespace OpenRCT2::Ui::Screensaver".to_string());
    lines.push(String::new());
    Ok(lines.join("\n"))
}

/// A PNG of the runs at `scale`, on a dark grey ground.
pub fn preview(spans: &[Span], pal: &[[i64; 3]], scale: usize) -> Result<Vec<u8>, Error> {
    let size = SIZE * scale;
    let mut rows = vec![[0x28u8, 0x28, 0x28].repeat(size); size];
    for s in spans {
        let colour = pal.get(s.index as usize).ok_or(Error::Msg("list index out of range".into()))?;
        let mut rgb = [0u8; 3];
        for (o, &v) in rgb.iter_mut().zip(colour) {
            *o = u8::try_from(v).map_err(|_| Error::Msg("bytes must be in range(0, 256)".into()))?;
        }
        let (y, x, len) = (s.y as usize, s.x as usize, s.length as usize);
        for row in rows.iter_mut().skip(y * scale).take(scale) {
            let (from, to) = (x * scale * 3, (x + len) * scale * 3);
            let Some(dst) = row.get_mut(from..to) else { return msg("span outside the picture") };
            for px in dst.chunks_exact_mut(3) {
                px.copy_from_slice(&rgb);
            }
        }
        if (y + 1) * scale > size {
            return msg("list index out of range");
        }
    }
    Ok(crate::png::encode(&rows, size as u32, 3))
}
