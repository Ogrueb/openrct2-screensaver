//! The park data the ride stages read, in the order the park file stores it.

use std::collections::{BTreeMap, HashMap};

use parkread::park::{Cursor, ParkFile};
use spots::scene::Map;

use crate::error::{Result, RouteError};
use crate::track::Spot;

const CHUNK_TILES: u32 = 0x30;
const KIND_TRACK: u8 = 2;
const HIDDEN: u8 = 0x30;
const LAST_ELEMENT_OF_TILE: u8 = 0x80;
const GRID: i64 = 1001;

/// A dictionary that keeps the place of the first insertion of a key.
#[derive(Debug, Clone)]
pub struct Ordered<V> {
    items: Vec<(Spot, V)>,
    index: HashMap<Spot, usize>,
}

impl<V> Default for Ordered<V> {
    fn default() -> Self {
        Ordered { items: Vec::new(), index: HashMap::new() }
    }
}

impl<V> Ordered<V> {
    pub fn insert(&mut self, key: Spot, value: V) {
        match self.index.get(&key) {
            Some(&i) => self.items[i].1 = value,
            None => {
                self.index.insert(key, self.items.len());
                self.items.push((key, value));
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &(Spot, V)> {
        self.items.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Visible track elements by (x, y, base height): the ride, and the direction the piece was built in.
#[derive(Debug, Clone, Default)]
pub struct TrackData {
    pub rides: Ordered<i64>,
    pub pieces: Ordered<(i64, i64)>,
}

/// Reads the tile chunk's elements for the visible track, as `track_rides` and `track_pieces` do.
pub fn track_data(park: &ParkFile) -> Result<Option<TrackData>> {
    let Some(mut cursor) = park.chunk(CHUNK_TILES) else {
        return Ok(None);
    };
    read_track(&mut cursor).map(Some)
}

fn read_track(cursor: &mut Cursor<'_>) -> Result<TrackData> {
    cursor.u32()?;
    cursor.u32()?;
    let n = cursor.u32()? as u64;
    let raw = cursor.take(n * 16);
    if (raw.len() as u64) < n * 16 {
        return Err(RouteError::Park("tile chunk is truncated".into()));
    }
    let mut data = TrackData::default();
    let mut tile = 0i64;
    for element in raw.chunks_exact(16) {
        let (kind, flags) = (element[0], element[1]);
        if (kind & 0x3C) >> 2 == KIND_TRACK && flags & HIDDEN == 0 {
            let key = (tile % GRID, tile / GRID, i64::from(element[2]));
            let ride = i64::from(u16::from_le_bytes([element[12], element[13]]));
            data.rides.insert(key, ride);
            data.pieces.insert(key, (ride, i64::from(kind & 3)));
        }
        if flags & LAST_ELEMENT_OF_TILE != 0 {
            tile += 1;
        }
    }
    Ok(data)
}

/// A ride's own facts the stages read.
#[derive(Debug, Clone, PartialEq)]
pub struct RideInfo {
    pub status: i64,
    pub name: String,
}

pub type RideTable = BTreeMap<i64, RideInfo>;

/// Everything the ride pans read of a park.
pub struct RideScene<'a> {
    pub map: &'a Map,
    pub rides: &'a Ordered<i64>,
    pub pieces: &'a Ordered<(i64, i64)>,
    /// (x, y, z, ride, velocity, orientation) of every vehicle.
    pub vehicles: &'a [[i64; 6]],
    pub info: &'a RideTable,
    /// Whether the water levels are known (a boat ride's channel hides track under water).
    pub water: bool,
}
