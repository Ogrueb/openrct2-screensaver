//! Reading a park from a file or archive into the map the stages work on.

use parkread::park::ParkFile;
use spots::scene::Map;

use crate::error::{Result, ViewError};

pub use parkdata::root::project_root;

fn input(e: impl std::fmt::Display) -> ViewError {
    ViewError::Input(e.to_string())
}

/// A `.park` file, or the latest park of a zip (or the named member).
pub fn read_park(path: &str, member: Option<&str>) -> Result<ParkFile> {
    let (_, bytes) = parkdata::parkinfo::read_park_bytes(path, member).map_err(input)?;
    ParkFile::parse(&bytes).map_err(input)
}

/// The built map of a park. `still_track` (the share of active weight that the track of resting rides keeps)
/// and `large_scenery_once` apply the two reweighings the generator's options ask for.
pub fn load_map(park: &ParkFile, still_track: Option<f64>, large_scenery_once: bool) -> Result<Map> {
    let scene = park.scene().map_err(input)?.ok_or(ViewError::Input("the park has no tile chunk".into()))?;
    let mut map = Map::from_scene(scene)?;
    if let Some(keep) = still_track {
        let rides = park.track_rides().map_err(input)?.ok_or(ViewError::Input("the park has no tile chunk".into()))?;
        let vehicles = park.vehicles().map_err(input)?.ok_or(ViewError::Input("the park has no entity chunk".into()))?;
        let moving = vehicles.iter().filter(|v| v.4 != 0).map(|v| i64::from(v.3)).collect();
        map.quiet_still_track(&rides, &moving, keep);
    }
    if large_scenery_once {
        let pieces = park.large_scenery_pieces().map_err(input)?.ok_or(ViewError::Input("the park has no tile chunk".into()))?;
        map.share_large_scenery(&pieces);
    }
    Ok(map)
}
