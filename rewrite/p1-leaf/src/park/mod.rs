//! The `.park` container (OrcaStream) and the chunk readers on top of it.

mod container;
mod cursor;
mod error;
mod gzip;
mod objects;
mod ordered;
mod plugin_json;
mod report;
mod rides;
mod sections;
mod tiles;
mod vehicles;

use std::collections::BTreeMap;

use serde::Serialize;

pub use container::{ChunkEntry, Header, ParkFile};
pub use cursor::Cursor;
pub use error::ParkError;
pub use objects::{DescriptorSpan, ObjectRef, ObjectTable, PackedObject, PackedSpan};
pub use ordered::Ordered;
pub use report::Report;
pub use rides::Ride;
pub use objects::{packed as read_packed_objects, parse as read_object_table};
pub use sections::{park as read_park_section, scenario as read_scenario_section, Interface};
pub use tiles::{column_row, ByteSummary, Digest, Scene, Spot, Stack, TileSurvey, TrackSurvey};
pub use vehicles::Vehicle;

use error::Result;

const CHUNK_OBJECTS: u32 = 2;
const CHUNK_INTERFACE: u32 = 0x20;
const CHUNK_TILES: u32 = 0x30;
const CHUNK_ENTITIES: u32 = 0x31;
const CHUNK_RIDES: u32 = 0x32;
const CHUNK_PACKED_OBJECTS: u32 = 0x80;

/// The object chunk read three ways, plus the packed-object chunk when the file has one.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectsView {
    pub objects: ObjectTable,
    pub spans: Vec<DescriptorSpan>,
    pub packed: Option<Vec<PackedObject>>,
    pub packed_spans: Option<Vec<PackedSpan>>,
}

impl ParkFile {
    pub fn report(&self, name: &str) -> Result<Report> {
        report::build(self, name)
    }

    pub fn tiles(&self) -> Result<Option<TileSurvey>> {
        self.chunk(CHUNK_TILES).map(tiles::survey).transpose()
    }

    pub fn scene(&self) -> Result<Option<Scene>> {
        self.chunk(CHUNK_TILES).map(tiles::scene).transpose()
    }

    pub fn track_rides(&self) -> Result<Option<BTreeMap<Spot, u16>>> {
        self.chunk(CHUNK_TILES).map(tiles::track_rides).transpose()
    }

    pub fn large_scenery_pieces(&self) -> Result<Option<BTreeMap<Spot, (u16, u8)>>> {
        self.chunk(CHUNK_TILES).map(tiles::large_scenery_pieces).transpose()
    }

    pub fn tracks(&self) -> Result<Option<TrackSurvey>> {
        self.chunk(CHUNK_TILES).map(tiles::tracks).transpose()
    }

    pub fn vehicles(&self) -> Result<Option<Vec<Vehicle>>> {
        self.chunk(CHUNK_ENTITIES).map(vehicles::parse).transpose()
    }

    pub fn rides(&self) -> Result<Option<BTreeMap<u32, Ride>>> {
        self.chunk(CHUNK_RIDES).map(|cur| rides::parse(cur, self.header.target)).transpose()
    }

    pub fn objects(&self) -> Result<Option<ObjectsView>> {
        let Some(cur) = self.chunk(CHUNK_OBJECTS) else {
            return Ok(None);
        };
        let objects = objects::parse(cur.clone())?;
        let spans = objects::spans(cur)?;
        let (packed, packed_spans) = match self.chunk(CHUNK_PACKED_OBJECTS) {
            Some(cur) => (Some(objects::packed(cur.clone())?), Some(objects::packed_spans(cur)?)),
            None => (None, None),
        };
        Ok(Some(ObjectsView { objects, spans, packed, packed_spans }))
    }

    pub fn interface(&self) -> Result<Option<Interface>> {
        self.chunk(CHUNK_INTERFACE).map(sections::interface).transpose()
    }
}
