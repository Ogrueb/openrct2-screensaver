use std::collections::BTreeMap;

use serde::Serialize;
use sha2::{Digest as _, Sha256};

use super::cursor::Cursor;
use super::error::{ParkError, Result};

const GRID: usize = 1001;
const RECORD: usize = 16;
const KIND_MASK: u8 = 0x3C;
const FLAG_GHOST: u8 = 0x10;
const FLAG_INVISIBLE: u8 = 0x20;
const FLAG_LAST_ON_TILE: u8 = 0x80;
const HIDDEN: u8 = FLAG_GHOST | FLAG_INVISIBLE;

const KIND_NAMES: [&str; 8] =
    ["surface", "path", "track", "smallScenery", "entrance", "wall", "largeScenery", "banner"];
const KIND_TRACK: u8 = 2;
const KIND_WALL: u8 = 5;
const KIND_LARGE_SCENERY: u8 = 6;

/// One 16-byte tile element; the last one of a truncated table may be short.
#[derive(Clone, Copy)]
pub struct Element<'a>(&'a [u8]);

impl Element<'_> {
    fn byte(&self, at: usize) -> Result<u8> {
        self.0.get(at).copied().ok_or(ParkError::Truncated)
    }

    fn u16(&self, at: usize) -> Result<u16> {
        match self.0.get(at..at + 2) {
            Some(&[lo, hi]) => Ok(u16::from_le_bytes([lo, hi])),
            _ => Err(ParkError::Truncated),
        }
    }

    fn kind(&self) -> Result<u8> {
        Ok((self.byte(0)? & KIND_MASK) >> 2)
    }

    fn flags(&self) -> Result<u8> {
        self.byte(1)
    }

    fn base(&self) -> Result<u8> {
        self.byte(2)
    }

    fn clearance(&self) -> Result<u8> {
        self.byte(3)
    }

    fn visible(&self) -> Result<bool> {
        Ok(self.flags()? & HIDDEN == 0)
    }
}

/// The tile element table: its map size and the packed elements.
pub struct TileTable<'a> {
    pub width: u32,
    pub height: u32,
    count: u32,
    raw: &'a [u8],
}

pub struct Placed<'a> {
    /// Index on the flat 1001-wide grid of the tile the element belongs to.
    pub tile: usize,
    pub element: Element<'a>,
}

pub fn column_row(tile: usize) -> (usize, usize) {
    (tile % GRID, tile / GRID)
}

impl<'a> TileTable<'a> {
    pub fn read(cursor: &mut Cursor<'a>) -> Result<Self> {
        let width = cursor.u32()?;
        let height = cursor.u32()?;
        let count = cursor.u32()?;
        let raw = cursor.take(u64::from(count) * RECORD as u64);
        Ok(TileTable { width, height, count, raw })
    }

    pub fn elements(&self) -> impl Iterator<Item = Result<Placed<'a>>> + '_ {
        let mut tile = 0usize;
        (0..self.count as usize).map(move |index| {
            let record = self.raw.get(index * RECORD..).filter(|r| !r.is_empty()).ok_or(ParkError::Truncated)?;
            let element = Element(&record[..record.len().min(RECORD)]);
            let placed = Placed { tile, element };
            if element.flags()? & FLAG_LAST_ON_TILE != 0 {
                tile += 1;
            }
            Ok(placed)
        })
    }
}

#[derive(Serialize)]
pub struct Digest {
    pub count: usize,
    pub sha256: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ByteSummary {
    pub sha256: String,
    pub non_zero: usize,
    pub sum: u64,
}

pub fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn digest_lines(lines: &[String]) -> Digest {
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    Digest { count: lines.len(), sha256: hex_sha256(text.as_bytes()) }
}

fn summarize(bytes: &[u8]) -> ByteSummary {
    ByteSummary {
        sha256: hex_sha256(bytes),
        non_zero: bytes.iter().filter(|&&b| b != 0).count(),
        sum: bytes.iter().map(|&b| u64::from(b)).sum(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TileSurvey {
    pub map_size: (u32, u32),
    pub elements: Digest,
    pub surface: ByteSummary,
    pub water: ByteSummary,
}

/// The visible non-surface elements of one tile, as (base, clearance, kind).
pub struct Stack {
    pub tile: usize,
    pub base_sum: u32,
    pub top: u8,
    pub pieces: Vec<(u8, u8, u8)>,
}

/// Visible non-surface elements per tile (in tile order), plus the per-tile surface heights.
fn visible_stacks(table: &TileTable<'_>) -> Result<(Vec<Stack>, Vec<u8>)> {
    let mut stacks: Vec<Stack> = Vec::new();
    let mut surface = vec![0u8; GRID * GRID];
    for placed in table.elements() {
        let Placed { tile, element } = placed?;
        let kind = element.kind()?;
        if kind != 0 {
            if element.visible()? {
                if stacks.last().map(|s| s.tile) != Some(tile) {
                    stacks.push(Stack { tile, base_sum: 0, top: 0, pieces: Vec::new() });
                }
                if let Some(stack) = stacks.last_mut() {
                    let (base, clearance) = (element.base()?, element.clearance()?);
                    stack.base_sum += u32::from(base);
                    stack.top = stack.top.max(clearance);
                    stack.pieces.push((base, clearance, kind));
                }
            }
        } else if let Some(slot) = surface.get_mut(tile) {
            *slot = element.base()?;
        }
    }
    Ok((stacks, surface))
}

fn water_levels(table: &TileTable<'_>) -> Result<Vec<u8>> {
    let mut water = vec![0u8; GRID * GRID];
    for placed in table.elements() {
        let Placed { tile, element } = placed?;
        if element.kind()? == 0 {
            if let Some(slot) = water.get_mut(tile) {
                let level = element.byte(6)?;
                *slot = level.checked_mul(2).ok_or(ParkError::WaterLevelRange(level))?; // the byte array refuses values past 255
            }
        }
    }
    Ok(water)
}

pub fn survey(mut cursor: Cursor<'_>) -> Result<TileSurvey> {
    let table = TileTable::read(&mut cursor)?;
    let (stacks, surface) = visible_stacks(&table)?;
    let water = water_levels(&table)?;
    let lines: Vec<String> = stacks
        .iter()
        .map(|stack| {
            let (x, y) = column_row(stack.tile);
            let pieces: Vec<String> =
                stack.pieces.iter().map(|(base, clearance, kind)| format!("{base}:{clearance}:{kind}")).collect();
            format!("{x},{y},{},{},{},{}", stack.pieces.len(), stack.base_sum, stack.top, pieces.join(";"))
        })
        .collect();
    Ok(TileSurvey {
        map_size: (table.width, table.height),
        elements: digest_lines(&lines),
        surface: summarize(&surface),
        water: summarize(&water),
    })
}

/// Sorted by column, then row, then base height.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Spot {
    pub x: usize,
    pub y: usize,
    pub base: u8,
}

fn collect_spots<V>(
    table: &TileTable<'_>,
    wanted: impl Fn(u8, u8) -> bool,
    value: impl Fn(&Element<'_>) -> Result<V>,
) -> Result<BTreeMap<Spot, V>> {
    let mut found: BTreeMap<Spot, V> = BTreeMap::new();
    for placed in table.elements() {
        let Placed { tile, element } = placed?;
        if wanted(element.kind()?, element.flags()?) {
            let (x, y) = column_row(tile);
            found.insert(Spot { x, y, base: element.base()? }, value(&element)?);
        }
    }
    Ok(found)
}

fn track_digest<V: Copy>(
    table: &TileTable<'_>,
    wanted: impl Fn(u8, u8) -> bool,
    value: impl Fn(&Element<'_>) -> Result<V>,
    row: impl Fn(V) -> String,
) -> Result<Digest> {
    let found = collect_spots(table, wanted, value)?;
    let lines: Vec<String> =
        found.into_iter().map(|(spot, v)| format!("{},{},{},{}", spot.x, spot.y, spot.base, row(v))).collect();
    Ok(digest_lines(&lines))
}

/// What the scoring stage reads of the tile chunk: the map size, the visible stacks in tile order,
/// and each tile's surface base height and water level on the flat 1001-wide grid.
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub stacks: Vec<Stack>,
    pub surface: Vec<u8>,
    pub water: Vec<u8>,
}

pub fn scene(mut cursor: Cursor<'_>) -> Result<Scene> {
    let table = TileTable::read(&mut cursor)?;
    let (stacks, surface) = visible_stacks(&table)?;
    let water = water_levels(&table)?;
    Ok(Scene { width: table.width, height: table.height, stacks, surface, water })
}

/// The ride of every visible track element.
pub fn track_rides(mut cursor: Cursor<'_>) -> Result<BTreeMap<Spot, u16>> {
    let table = TileTable::read(&mut cursor)?;
    collect_spots(&table, |k, f| k == KIND_TRACK && f & HIDDEN == 0, |e| e.u16(12))
}

/// The (object entry, piece index) of every visible large scenery element.
pub fn large_scenery_pieces(mut cursor: Cursor<'_>) -> Result<BTreeMap<Spot, (u16, u8)>> {
    let table = TileTable::read(&mut cursor)?;
    collect_spots(&table, |k, f| k == KIND_LARGE_SCENERY && f & HIDDEN == 0, |e| Ok((e.u16(5)?, e.byte(9)?)))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSurvey {
    pub track_rides: Digest,
    pub track_rides_all: Digest,
    pub track_pieces: Digest,
    pub large_scenery: Digest,
}

pub fn tracks(mut cursor: Cursor<'_>) -> Result<TrackSurvey> {
    let table = TileTable::read(&mut cursor)?;
    let ride = |e: &Element<'_>| e.u16(12);
    let ride_row = |v: u16| v.to_string();
    let track_rides = track_digest(&table, |k, f| k == KIND_TRACK && f & HIDDEN == 0, ride, ride_row)?;
    let track_rides_all = track_digest(&table, |k, _| k == KIND_TRACK, ride, ride_row)?;
    let track_pieces = track_digest(
        &table,
        |k, f| k == KIND_TRACK && f & HIDDEN == 0,
        |e| Ok((e.u16(12)?, e.byte(0)? & 3)),
        |(ride, direction)| format!("{ride},{direction}"),
    )?;
    let large_scenery = track_digest(
        &table,
        |k, f| k == KIND_LARGE_SCENERY && f & HIDDEN == 0,
        |e| Ok((e.u16(5)?, e.byte(9)?)),
        |(object, piece)| format!("{object},{piece}"),
    )?;
    Ok(TrackSurvey { track_rides, track_rides_all, track_pieces, large_scenery })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TileStats {
    pub map_size: (u32, u32),
    pub tile_elements: u32,
    pub by_type: BTreeMap<String, u64>,
    pub invisible: BTreeMap<String, u64>,
    pub ghost: u64,
    pub non_wall_zero_clearance: u64,
    pub max_elements_on_one_tile: u64,
    pub tiles_by_stack_depth: BTreeMap<u32, u64>,
    pub max_clearance_z: u8,
    pub content_bounds: [i64; 4],
    pub tiles_counted: usize,
}

pub fn stats(mut cursor: Cursor<'_>) -> Result<TileStats> {
    let table = TileTable::read(&mut cursor)?;
    let mut stats = TileStats {
        map_size: (table.width, table.height),
        tile_elements: table.count,
        by_type: BTreeMap::new(),
        invisible: BTreeMap::new(),
        ghost: 0,
        non_wall_zero_clearance: 0,
        max_elements_on_one_tile: 0,
        tiles_by_stack_depth: BTreeMap::new(),
        max_clearance_z: 0,
        content_bounds: [1_000_000_000, 1_000_000_000, -1, -1],
        tiles_counted: 0,
    };
    let mut stack = 0u64;
    for placed in table.elements() {
        let Placed { tile, element } = placed?;
        let (flags, base, clearance) = (element.flags()?, element.base()?, element.clearance()?);
        let kind = element.kind()?;
        let name = KIND_NAMES.get(usize::from(kind)).map_or_else(|| kind.to_string(), |n| (*n).to_owned());
        *stats.by_type.entry(name.clone()).or_default() += 1;
        stack += 1;
        if flags & FLAG_INVISIBLE != 0 {
            *stats.invisible.entry(name).or_default() += 1;
        }
        if flags & FLAG_GHOST != 0 {
            stats.ghost += 1;
        }
        if kind != 0 {
            if clearance <= base && kind != KIND_WALL {
                stats.non_wall_zero_clearance += 1;
            }
            let (x, y) = column_row(tile);
            let (x, y) = (x as i64, y as i64);
            let bounds = &mut stats.content_bounds;
            *bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
        stats.max_clearance_z = stats.max_clearance_z.max(clearance);
        if flags & FLAG_LAST_ON_TILE != 0 {
            stats.max_elements_on_one_tile = stats.max_elements_on_one_tile.max(stack);
            *stats.tiles_by_stack_depth.entry(stack.min(100) as u32 / 10 * 10).or_default() += 1;
            stack = 0;
            stats.tiles_counted += 1;
        }
    }
    Ok(stats)
}
