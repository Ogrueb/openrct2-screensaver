//! The built map as the scoring stage sees it: per tile the visible elements, plus the ground and water.

use std::collections::{BTreeMap, HashSet};

use parkread::park::{column_row, ParkFile, Scene, Spot};

use crate::error::{Result, SpotsError};

pub const GRID: usize = 1001;
const CHUNK_TILES: u32 = 0x30;
const CHUNK_ENTITIES: u32 = 0x31;
const KIND_TRACK: u8 = 2;
const KIND_LARGE_SCENERY: u8 = 6;
/// Active kinds: path, track, entrance.
const ACTIVE_KINDS: [u8; 3] = [1, 2, 4];

/// How much of an element counts, and of that how much as active.
#[derive(Clone, Copy, Debug)]
struct Weight {
    share: f64,
    /// `None`: active exactly when the kind is an active one.
    active: Option<f64>,
}

/// An element's weight divided into what counts as active and what as static scenery.
#[derive(Clone, Copy, Debug)]
pub struct Split {
    pub active: f64,
    pub still: f64,
}

#[derive(Clone, Debug)]
pub struct Element {
    pub base: u8,
    pub clear: u8,
    pub kind: u8,
    weight: Weight,
}

impl Element {
    pub fn split(&self) -> Split {
        let active = self.weight.active.unwrap_or(if ACTIVE_KINDS.contains(&self.kind) { 1.0 } else { 0.0 });
        Split { active, still: (1.0 - active) * self.weight.share }
    }

    /// Identity for backdrop detection: the numbers the park stores.
    pub fn signature(&self) -> (u8, u8, u8) {
        (self.base, self.clear, self.kind)
    }
}

#[derive(Debug)]
pub struct Tile {
    pub x: i64,
    pub y: i64,
    /// Sum of the elements' base heights, in height steps.
    pub base_sum: u32,
    /// Highest clearance, in height steps.
    pub top: u8,
    pub elements: Vec<Element>,
}

pub struct Map {
    pub width: i64,
    pub height: i64,
    /// Built tiles, ordered by row then column.
    pub tiles: Vec<Tile>,
    slot: Vec<u32>,
    surface: Vec<u8>,
    water: Vec<u8>,
}

const NO_TILE: u32 = u32::MAX;

impl Map {
    pub fn from_scene(scene: Scene) -> Result<Map> {
        let mut slot = vec![NO_TILE; GRID * GRID];
        let mut tiles = Vec::with_capacity(scene.stacks.len());
        for stack in scene.stacks {
            let (x, y) = column_row(stack.tile);
            let cell = slot.get_mut(stack.tile).ok_or(SpotsError::Degenerate("a tile lies past the grid"))?;
            *cell = u32::try_from(tiles.len()).map_err(|_| SpotsError::Degenerate("too many tiles"))?;
            let elements = stack
                .pieces
                .iter()
                .map(|&(base, clear, kind)| Element { base, clear, kind, weight: Weight { share: 1.0, active: None } })
                .collect();
            tiles.push(Tile { x: x as i64, y: y as i64, base_sum: stack.base_sum, top: stack.top, elements });
        }
        Ok(Map {
            width: i64::from(scene.width),
            height: i64::from(scene.height),
            tiles,
            slot,
            surface: scene.surface,
            water: scene.water,
        })
    }

    pub fn tile_index(&self, x: i64, y: i64) -> Option<usize> {
        if !(0..GRID as i64).contains(&x) || !(0..GRID as i64).contains(&y) {
            return None;
        }
        match self.slot[y as usize * GRID + x as usize] {
            NO_TILE => None,
            n => Some(n as usize),
        }
    }

    /// Ground height of a tile inside the grid, in height steps.
    pub fn ground(&self, x: i64, y: i64) -> Option<u8> {
        if (0..GRID as i64).contains(&x) && (0..GRID as i64).contains(&y) {
            self.surface.get(y as usize * GRID + x as usize).copied()
        } else {
            None
        }
    }

    /// Ground height and water level read at the flat index `y * 1001 + x` (a map wider than the grid
    /// runs on into the next row).
    pub fn ground_and_water(&self, x: i64, y: i64) -> Result<(u8, u8)> {
        let at = usize::try_from(y * GRID as i64 + x).map_err(|_| SpotsError::Degenerate("tile off the grid"))?;
        match (self.surface.get(at), self.water.get(at)) {
            (Some(&g), Some(&w)) => Ok((g, w)),
            _ => Err(SpotsError::Degenerate("map reaches past the grid")),
        }
    }

    /// Water surface level of a tile, in height steps (0 without water).
    pub fn water(&self, x: i64, y: i64) -> Option<u8> {
        if (0..GRID as i64).contains(&x) && (0..GRID as i64).contains(&y) {
            self.water.get(y as usize * GRID + x as usize).copied()
        } else {
            None
        }
    }

    /// World height of the top of whatever stands on a tile, ground included.
    pub fn tile_top(&self, tile: &Tile) -> i64 {
        i64::from(self.ground(tile.x, tile.y).unwrap_or(0).max(tile.top)) * 8
    }

    /// Drops the water and sizes the map to reach the furthest built or raised tile, as a run without a water map
    /// and a map size assumes.
    pub fn assume_open_map(&mut self) {
        self.water.iter_mut().for_each(|w| *w = 0);
        let built = self.tiles.iter().map(|t| t.x.max(t.y)).max().unwrap_or(0);
        let raised = self.surface.iter().enumerate().filter(|(_, &s)| s != 0).map(|(i, _)| (i % GRID).max(i / GRID)).max().unwrap_or(0);
        let far = built.max(raised as i64);
        self.width = far + 2;
        self.height = far + 2;
    }

    /// Replaces the built tiles (given in row-major order), as a filtered copy of the map needs.
    pub fn replace_tiles(&mut self, tiles: Vec<Tile>) -> Result<()> {
        self.slot.iter_mut().for_each(|s| *s = NO_TILE);
        for (n, t) in tiles.iter().enumerate() {
            let cell = usize::try_from(t.y * GRID as i64 + t.x).ok().and_then(|i| self.slot.get_mut(i));
            *cell.ok_or(SpotsError::Degenerate("a tile lies past the grid"))? = n as u32;
        }
        self.tiles = tiles;
        Ok(())
    }

    /// Track of rides with no moving vehicle becomes static scenery, all but `keep` of it.
    pub fn quiet_still_track(&mut self, rides: &BTreeMap<Spot, u16>, moving: &HashSet<i64>, keep: f64) {
        for tile in &mut self.tiles {
            for e in tile.elements.iter_mut().filter(|e| e.kind == KIND_TRACK) {
                let spot = Spot { x: tile.x as usize, y: tile.y as usize, base: e.base };
                let ride = rides.get(&spot).map_or(-1, |&r| i64::from(r));
                if !moving.contains(&ride) {
                    // the quiet track gets a kind of its own, past the park's kinds
                    e.kind = 8;
                    e.weight = Weight { share: 1.0, active: Some(keep) };
                }
            }
        }
    }

    /// Every tile of a large scenery object weighs 1 / (the object's piece count).
    pub fn share_large_scenery(&mut self, pieces: &BTreeMap<Spot, (u16, u8)>) {
        let mut covered: BTreeMap<u16, u32> = BTreeMap::new();
        for &(object, piece) in pieces.values() {
            let n = covered.entry(object).or_insert(1);
            *n = (*n).max(u32::from(piece) + 1);
        }
        for tile in &mut self.tiles {
            for e in tile.elements.iter_mut().filter(|e| e.kind == KIND_LARGE_SCENERY) {
                let spot = Spot { x: tile.x as usize, y: tile.y as usize, base: e.base };
                if let Some((object, _)) = pieces.get(&spot) {
                    e.weight.share = 1.0 / f64::from(covered[object]);
                }
            }
        }
    }
}

/// What the scoring stage needs from a park file, ready for scoring; `None` when a chunk is missing.
pub fn load(park: &ParkFile, options: &crate::options::Options) -> Result<Option<Map>> {
    use crate::options::TrackActivity;
    let Some(scene) = park.scene()? else {
        return Ok(None);
    };
    let mut map = Map::from_scene(scene)?;
    if let TrackActivity::Moving | TrackActivity::Share(_) = options.track_activity {
        let keep = match options.track_activity {
            TrackActivity::Share(share) => share,
            _ => 0.0,
        };
        let rides = park.track_rides()?.ok_or(SpotsError::MissingChunk(CHUNK_TILES))?;
        let vehicles = park.vehicles()?.ok_or(SpotsError::MissingChunk(CHUNK_ENTITIES))?;
        let moving = vehicles.iter().filter(|v| v.4 != 0).map(|v| i64::from(v.3)).collect();
        map.quiet_still_track(&rides, &moving, keep);
    }
    if options.large_scenery_once {
        let pieces = park.large_scenery_pieces()?.ok_or(SpotsError::MissingChunk(CHUNK_TILES))?;
        map.share_large_scenery(&pieces);
    }
    Ok(Some(map))
}
