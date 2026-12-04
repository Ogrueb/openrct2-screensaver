//! The scoring stage of the screensaver's view generator: where a park's close-ups are, and how much each is worth.
#![forbid(unsafe_code)]

pub mod bounds;
pub mod error;
pub mod exact;
pub mod fill;
pub mod jitter;
mod layers;
pub mod occlusion;
pub mod options;
pub mod picks;
pub mod pool;
pub mod report;
pub mod scene;

use parkread::park::ParkFile;
use serde_json::Value;

pub use error::{Result, SpotsError};
pub use options::Options;
pub use report::Report;

const CHUNK_TILES: u32 = 0x30;

/// Scores a park. `None` when the file lacks the tile or the interface chunk.
pub fn analyze(park: &ParkFile, request_options: &Value) -> Result<Option<Report>> {
    if park.chunk(CHUNK_TILES).is_none() {
        return Ok(None);
    }
    let Some(interface) = park.interface()? else {
        return Ok(None);
    };
    let options = Options::from_json(request_options, interface.rotation)?;
    let Some(map) = scene::load(park, &options)? else {
        return Ok(None);
    };
    let Some(pool) = pool::build(&map, &options)? else {
        return Ok(Some(Report::empty()));
    };
    let picks = picks::choose(&pool, &options)?;
    Ok(Some(Report::new(&pool, &picks)))
}
