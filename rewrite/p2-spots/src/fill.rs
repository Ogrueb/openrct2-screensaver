//! How much of a window around a view shows built content: the map painted at each angle, in blocks.

use std::collections::{HashMap, HashSet};

use crate::bounds::turned;
use crate::error::{Result, SpotsError};
use crate::options::Options;
use crate::scene::{Element, Map, Tile};

/// Zoom-0 screen pixels per raster block (half a tile's width).
const BLOCK: i64 = 32;
/// Maps beyond this size in either direction are refused (the raster would not fit in memory).
const MAX_MAP: i64 = 4096;
const TOWARD_CAMERA: [(i64, i64); 4] = [(1, 1), (-1, 1), (-1, -1), (1, -1)];

/// What the park uses as backdrop: a ground height and element shapes that count as void.
struct Backdrop {
    floor: Option<u8>,
    cover: HashSet<(u8, u8, u8)>,
    depth: i64,
}

impl Backdrop {
    fn detect(map: &Map, options: &Options) -> Result<Backdrop> {
        let (w, h) = (map.width, map.height);
        let tiles = ((w - 2) * (h - 2)).max(1);
        let interior = |t: &&Tile| 1 <= t.x && t.x < w - 1 && 1 <= t.y && t.y < h - 1;
        let mut shapes: HashMap<(u8, u8, u8), i64> = HashMap::new();
        for tile in map.tiles.iter().filter(interior) {
            let distinct: HashSet<_> = tile.elements.iter().map(Element::signature).collect();
            for shape in distinct {
                *shapes.entry(shape).or_default() += 1;
            }
        }
        let cover_min = options.cover_share * tiles as f64;
        let cover = shapes.into_iter().filter(|&(_, n)| n as f64 >= cover_min).map(|(shape, _)| shape).collect();
        let mut backdrop = Backdrop { floor: None, cover, depth: options.water_depth };

        // most common ground height; the first met wins a tie
        let mut count = [0i64; 256];
        let mut met: Vec<u8> = Vec::new();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let (ground, _) = map.ground_and_water(x, y)?;
                if count[usize::from(ground)] == 0 {
                    met.push(ground);
                }
                count[usize::from(ground)] += 1;
            }
        }
        let mut best: Option<u8> = None;
        for &g in &met {
            if best.is_none_or(|b| count[usize::from(g)] > count[usize::from(b)]) {
                best = Some(g);
            }
        }
        if let Some(height) = best {
            let n = count[usize::from(height)];
            if n as f64 >= options.floor_share * tiles as f64 {
                let mut empty = 0i64;
                for y in 1..h - 1 {
                    for x in 1..w - 1 {
                        let (ground, _) = map.ground_and_water(x, y)?;
                        let built = match map.tile_index(x, y) {
                            Some(i) => backdrop.shown(map, &map.tiles[i])?.next().is_some(),
                            None => false,
                        };
                        if ground == height && !built {
                            empty += 1;
                        }
                    }
                }
                if empty * 2 >= n {
                    backdrop.floor = Some(height);
                }
            }
        }
        Ok(backdrop)
    }

    /// The tile's elements that are seen: not backdrop cover, not under shallow water.
    fn shown<'a>(&'a self, map: &Map, tile: &'a Tile) -> Result<impl Iterator<Item = &'a Element> + 'a> {
        let (ground, level) = map.ground_and_water(tile.x, tile.y)?;
        let submerged = if ground < level && i64::from(level) <= i64::from(ground) + self.depth { level } else { 0 };
        Ok(tile.elements.iter().filter(move |e| !self.cover.contains(&e.signature()) && e.clear > submerged))
    }
}

/// What a block of the painted map shows (the void is left unmarked).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paint {
    Void,
    /// Backdrop or an earth wall.
    Wall,
    Land,
    Content,
}

/// The blocks of one angle, as summed-area tables so a window's blocks count in constant time.
#[derive(Debug)]
struct Raster {
    col0: i64,
    row0: i64,
    cols: i64,
    rows: i64,
    content: Vec<u32>,
    bare: Vec<u32>,
}

impl Raster {
    fn empty() -> Raster {
        Raster { col0: 0, row0: 0, cols: 0, rows: 0, content: Vec::new(), bare: Vec::new() }
    }

    /// Window of blocks (r0..r1, c0..c1), clamped to the raster: its sum in `table`.
    fn area(&self, table: &[u32], rows: (i64, i64), cols: (i64, i64)) -> f64 {
        let stride = (self.cols + 1) as usize;
        let at = |r: i64, c: i64| f64::from(table[r as usize * stride + c as usize]);
        at(rows.1, cols.1) - at(rows.0, cols.1) - at(rows.1, cols.0) + at(rows.0, cols.0)
    }
}

/// Dense paint of the blocks, with the extent of what was painted.
struct Canvas {
    cells: Vec<Paint>,
    cols: i64,
    col_offset: i64,
    row_offset: i64,
    extent: Option<[i64; 4]>,
}

impl Canvas {
    fn new(m: i64) -> Canvas {
        let (cols, rows) = (4 * m + 5, 2 * m + 70);
        Canvas {
            cells: vec![Paint::Void; (cols * rows) as usize],
            cols,
            col_offset: 2 * m + 2,
            row_offset: m + 66,
            extent: None,
        }
    }

    fn paint(&mut self, col: i64, row: i64, paint: Paint) {
        let (c, r) = (col + self.col_offset, row + self.row_offset);
        if let Some(cell) = self.cells.get_mut((r * self.cols + c) as usize).filter(|_| c >= 0 && c < self.cols && r >= 0) {
            *cell = paint;
            let e = self.extent.get_or_insert([col, row, col, row]);
            *e = [e[0].min(col), e[1].min(row), e[2].max(col), e[3].max(row)];
        }
    }

    fn into_raster(self) -> Raster {
        let Some([c0, r0, c1, r1]) = self.extent else {
            return Raster::empty();
        };
        let (cols, rows) = (c1 - c0 + 1, r1 - r0 + 1);
        let stride = (cols + 1) as usize;
        let mut content = vec![0u32; stride * (rows + 1) as usize];
        let mut bare = content.clone();
        for row in 0..rows {
            let (mut run_content, mut run_bare) = (0, 0);
            for col in 0..cols {
                let i = ((row + r0 + self.row_offset) * self.cols + col + c0 + self.col_offset) as usize;
                match self.cells[i] {
                    Paint::Land => run_bare += 1,
                    Paint::Content => run_content += 1,
                    Paint::Void | Paint::Wall => {}
                }
                let (here, above) = ((row as usize + 1) * stride + col as usize + 1, row as usize * stride + col as usize + 1);
                content[here] = content[above] + run_content;
                bare[here] = bare[above] + run_bare;
            }
        }
        Raster { col0: c0, row0: r0, cols, rows, content, bare }
    }
}

/// The painted map at all four angles.
#[derive(Debug)]
pub struct Rasters([Raster; 4]);

impl Rasters {
    /// Paints the whole map back to front, as the game draws it: built content over its own height span,
    /// bare land or water, and nothing for the void, the backdrop and the earth walls under terrain drops.
    pub fn paint(map: &Map, options: &Options) -> Result<Rasters> {
        let (w, h) = (map.width, map.height);
        if w.max(h) > MAX_MAP {
            return Err(SpotsError::Degenerate("map too large for a frame raster"));
        }
        let backdrop = Backdrop::detect(map, options)?;
        let m = w.max(h).max(1);
        let mut rasters = [Raster::empty(), Raster::empty(), Raster::empty(), Raster::empty()];
        for (r, raster) in rasters.iter_mut().enumerate() {
            let r = r as u32;
            let (fx, fy) = TOWARD_CAMERA[r as usize];
            let toward = [(fx, fy), (fx, 0), (0, fy)];
            let mut order: Vec<(i64, i64, i64, i64)> = (1..h - 1)
                .flat_map(|y| (1..w - 1).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let (a, b) = turned(x as f64, y as f64, r);
                    (a as i64 + b as i64, a as i64, x, y)
                })
                .collect();
            order.sort_by_key(|t| t.0); // far to near; stable, so ties keep row-major order
            let mut canvas = Canvas::new(m);
            for (depth, a, x, y) in order {
                let b = depth - a;
                let bx = ((b - a) * 32).div_euclid(BLOCK);
                let (ground, water) = map.ground_and_water(x, y)?;
                let seen = ground.max(water); // the water's surface where there is water
                let by = (depth * 16 - i64::from(seen) * 8).div_euclid(BLOCK);
                let columns = [bx - 1, bx, bx + 1];
                let surface = if backdrop.floor == Some(ground) && seen == ground { Paint::Wall } else { Paint::Land };
                for col in columns {
                    canvas.paint(col, by, surface);
                }
                // the wall under the tile, down to the lowest neighbour in front, hides what stood behind
                let mut bottom = by + 1;
                for (dx, dy) in toward {
                    let (nx, ny) = (x + dx, y + dy);
                    let drop = if 1 <= nx && nx < w - 1 && 1 <= ny && ny < h - 1 {
                        let (g, wl) = map.ground_and_water(nx, ny)?;
                        i64::from(g.max(wl)) * 8
                    } else {
                        0
                    };
                    bottom = bottom.max((depth * 16 + (dx.abs() + dy.abs()) * 16 - drop).div_euclid(BLOCK));
                }
                for col in columns {
                    for row in by + 1..bottom {
                        canvas.paint(col, row, Paint::Wall);
                    }
                }
                if let Some(index) = map.tile_index(x, y) {
                    for e in backdrop.shown(map, &map.tiles[index])? {
                        let rows = (depth * 16 - i64::from(e.clear) * 8).div_euclid(BLOCK)
                            ..=(depth * 16 - i64::from(e.base) * 8).div_euclid(BLOCK);
                        for col in columns {
                            for row in rows.clone() {
                                canvas.paint(col, row, Paint::Content);
                            }
                        }
                    }
                }
            }
            *raster = canvas.into_raster();
        }
        Ok(Rasters(rasters))
    }

    /// Share of a window centred on a world point (tiles, world height) that shows built content, a block
    /// of bare land or water counting `land` of a content block.
    pub fn fill(&self, rotation: u32, at: [f64; 3], zoom: i32, screen: [f64; 2], land: f64) -> f64 {
        let raster = &self.0[(rotation & 3) as usize];
        let (a, b) = turned(at[0], at[1], rotation);
        let (cx, cy) = ((b - a) * 32.0, (a + b) * 16.0 - at[2]);
        let scale = 2f64.powi(zoom);
        let (hw, hh) = (screen[0] * scale / 2.0, screen[1] * scale / 2.0);
        let block = BLOCK as f64;
        let c0 = ((cx - hw) / block).floor() as i64 - raster.col0;
        let c1 = ((cx + hw) / block).floor() as i64 - raster.col0 + 1;
        let r0 = ((cy - hh) / block).floor() as i64 - raster.row0;
        let r1 = ((cy + hh) / block).floor() as i64 - raster.row0 + 1;
        let total = ((c1 - c0) * (r1 - r0)) as f64;
        let cols = (c0.clamp(0, raster.cols), c1.clamp(0, raster.cols));
        let rows = (r0.clamp(0, raster.rows), r1.clamp(0, raster.rows));
        if cols.1 <= cols.0 || rows.1 <= rows.0 {
            return 0.0;
        }
        (raster.area(&raster.content, rows, cols) + land * raster.area(&raster.bare, rows, cols)) / total
    }
}
