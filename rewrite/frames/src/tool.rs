//! The `mkframe` command: every piece at every scale, written as PNG files.

use crate::moulding::{Moulding, STYLES};
use crate::noise::Fractal;
use crate::pieces::{self, Linen, AERO_RADIUS, AERO_TINTS, CANVAS_H, CANVAS_W, GALLERY, GLOSS, WOOD_H, WOOD_LEN};
use crate::png::{self, Image};
use crate::render::{crop, cut_frame, mirror, render_with, texture};
use crate::{num::round, Error};
use crate::{moulding::{THICK, TILE}, mt::Random};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SCALES: [f64; 8] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
const MARBLE_SCALES: [usize; 3] = [1, 2, 3];
const CELL: f64 = 32.0;

/// What the command line asked for.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub out: PathBuf,
    pub preview: Option<PathBuf>,
    pub marble: Option<PathBuf>,
}

fn save(dir: &Path, name: String, rows: &Image) -> Result<(), Error> {
    std::fs::write(dir.join(name), png::encode(rows))?;
    Ok(())
}

fn pct(scale: f64) -> i64 {
    round(scale * 100.0)
}

fn velvets(out: &Path, fractal: &Fractal) -> Result<(), Error> {
    let mut rnd = Random::new(7);
    for scale in MARBLE_SCALES {
        for (name, rows) in pieces::velvet_tiles(fractal, &mut rnd, scale) {
            save(out, format!("velvet-{name}-{}.png", scale * 100), &rows)?;
        }
    }
    Ok(())
}

fn styles2(out: &Path) -> Result<(), Error> {
    for scale in SCALES {
        let p = pct(scale);
        for (name, tint) in AERO_TINTS {
            let colours = pieces::aero_colours(tint);
            let top = render_with(|x, y, _, _| pieces::aero_corner(&colours, x, y), AERO_RADIUS, scale);
            let plain = render_with(|x, y, _, _| pieces::aero_corner_plain(&colours, x, y), AERO_RADIUS, scale);
            for (part, fx, fy) in [("tl", false, false), ("tr", true, false), ("bl", false, true), ("br", true, true)] {
                let piece = mirror(if fy { &plain } else { &top }, fx, fy);
                save(out, format!("aero-{name}-{part}-{p}.png"), &piece)?;
            }
        }
        let size = 2.0 * GALLERY + TILE;
        let rows = render_with(pieces::gallery, size, scale);
        for (part, piece) in cut_frame(&rows, GALLERY, TILE, scale) {
            save(out, format!("gallery-{part}-{p}.png"), &piece)?;
        }
    }
    let linen = Linen::default();
    for scale in MARBLE_SCALES {
        for (name, rows) in pieces::frost_tiles(scale) {
            save(out, format!("aero-frost-{name}-{}.png", scale * 100), &rows)?;
        }
        let s = scale as f64;
        let sheet = texture(|x, y| pieces::gloss(x / GLOSS, y / GLOSS), GLOSS, GLOSS, s, 2);
        save(out, format!("aero-gloss-{}.png", scale * 100), &sheet)?;
        let canvas = texture(|x, y| linen.at(x, y), CANVAS_W as f64, CANVAS_H as f64, s, 2);
        save(out, format!("canvas-{}.png", scale * 100), &canvas)?;
    }
    Ok(())
}

/// Runs the whole command, writing to the `out` folder; prints the closing line to `stdout`.
pub fn run(opts: &Options, stdout: &mut dyn Write) -> Result<(), Error> {
    std::fs::create_dir_all(&opts.out)?;
    if opts.marble.is_some() {
        return Err(Error::Unsupported("--marble needs Pillow's image filters, which this port does not carry"));
    }
    let fractal = Fractal::default();
    velvets(&opts.out, &fractal)?;
    styles2(&opts.out)?;
    let mut preview: Option<Image> = None;
    let size = 2.0 * THICK + TILE;
    for scale in SCALES {
        let p = pct(scale);
        let mut rows = Vec::new();
        for style in &STYLES {
            let moulding = Moulding::new(style);
            rows = render_with(|x, y, w, h| moulding.shade(x, y, w, h), size, scale);
            for (part, piece) in cut_frame(&rows, THICK, TILE, scale) {
                save(&opts.out, format!("frame-{}-{part}-{p}.png", style.name), &piece)?;
            }
        }
        let strip = texture(|x, y| pieces::wood(&fractal, x, y), WOOD_LEN, WOOD_H, scale, 3);
        for k in 0..(WOOD_LEN / CELL) as usize {
            let x0 = round(k as f64 * CELL * scale) as usize;
            let x1 = round((k + 1) as f64 * CELL * scale) as usize;
            save(&opts.out, format!("wood-{k}-{p}.png"), &crop(&strip, x0, 0, x1, strip.len()))?;
        }
        if scale == SCALES[SCALES.len() - 1] {
            preview = Some(rows);
        }
    }
    if let (Some(path), Some(rows)) = (&opts.preview, &preview) {
        std::fs::write(path, png::encode(rows))?;
    }
    writeln!(stdout, "frame pieces at scales [1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4] -> {}", normpath(&opts.out))?;
    Ok(())
}

/// `os.path.normpath` on a POSIX path.
pub fn normpath(p: &Path) -> String {
    let s = p.to_string_lossy();
    if s.is_empty() {
        return ".".into();
    }
    let lead = if s.starts_with("//") && !s.starts_with("///") { "//" } else if s.starts_with('/') { "/" } else { "" };
    let mut parts: Vec<&str> = Vec::new();
    for c in s.split('/') {
        if c.is_empty() || c == "." {
            continue;
        }
        if c != ".." || (lead.is_empty() && parts.is_empty()) || parts.last() == Some(&"..") {
            parts.push(c);
        } else if !parts.is_empty() {
            parts.pop();
        }
    }
    let body = parts.join("/");
    if body.is_empty() && lead.is_empty() {
        ".".into()
    } else {
        format!("{lead}{body}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normpath_collapses() {
        assert_eq!(normpath(Path::new("/a/./b//c/../d")), "/a/b/d");
        assert_eq!(normpath(Path::new("../x/..")), "..");
        assert_eq!(normpath(Path::new("")), ".");
    }
}
