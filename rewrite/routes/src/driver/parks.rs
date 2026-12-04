//! Park data rebuilt from a request's `refs`, kept between calls.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use parkdata::parkinfo::read_park_bytes;
use parkdata::profiles::{self, Definitions};
use parkread::park::ParkFile;
use rctcall::serde_json::Value;
use rctcall::Failure;
use routes::parkscene::{track_data, RideInfo, RideTable, TrackData};
use spots::fill::Rasters;
use spots::scene::Map;
use spots::Options;

pub struct Loaded {
    pub map: Map,
    pub track: TrackData,
    pub vehicles: Vec<[i64; 6]>,
    pub info: RideTable,
    saved_rotation: u32,
    rasters: RefCell<HashMap<String, Rc<Rasters>>>,
}

fn failure(e: impl std::fmt::Display) -> Failure {
    Failure::Raised(e.to_string())
}

impl Loaded {
    fn open(refs: &Value) -> Result<Loaded, Failure> {
        let park = refs.get("park").ok_or_else(|| failure("the request has no park"))?;
        let file = park.get("file").and_then(Value::as_str).ok_or_else(|| failure("the park has no file"))?;
        let member = park.get("member").and_then(Value::as_str);
        let (_, bytes) = read_park_bytes(file, member).map_err(failure)?;
        let file = ParkFile::parse(&bytes).map_err(failure)?;
        let scene = file.scene().map_err(failure)?.ok_or_else(|| failure("the park has no tile chunk"))?;
        let mut map = Map::from_scene(scene).map_err(failure)?;
        let vehicles: Vec<[i64; 6]> = file
            .vehicles()
            .map_err(failure)?
            .unwrap_or_default()
            .iter()
            .map(|v| [v.0, v.1, v.2, v.3, v.4, v.5].map(i64::from))
            .collect();
        if let Some(keep) = refs.get("still_track").and_then(Value::as_f64) {
            let rides = file.track_rides().map_err(failure)?.unwrap_or_default();
            let moving: HashSet<i64> = vehicles.iter().filter(|v| v[4] != 0).map(|v| v[3]).collect();
            map.quiet_still_track(&rides, &moving, keep);
        }
        if refs.get("large_scenery").and_then(Value::as_bool) == Some(true) {
            let pieces = file.large_scenery_pieces().map_err(failure)?.unwrap_or_default();
            map.share_large_scenery(&pieces);
        }
        let info = file
            .rides()
            .map_err(failure)?
            .unwrap_or_default()
            .into_iter()
            .map(|(id, r)| (i64::from(id), RideInfo { status: i64::from(r.status), name: r.name }))
            .collect();
        let saved_rotation = file.interface().map_err(failure)?.map_or(0, |i| i.rotation);
        Ok(Loaded {
            map,
            track: track_data(&file).map_err(failure)?.unwrap_or_default(),
            vehicles,
            info,
            saved_rotation,
            rasters: RefCell::new(HashMap::new()),
        })
    }

    /// The frame rasters the pool options describe, painted once per park and options.
    pub fn rasters(&self, pool_opts: &Value) -> Result<Rc<Rasters>, Failure> {
        let key = pool_opts.to_string();
        if let Some(found) = self.rasters.borrow().get(&key) {
            return Ok(Rc::clone(found));
        }
        let options = Options::from_json(pool_opts, self.saved_rotation).map_err(failure)?;
        let painted = Rc::new(Rasters::paint(&self.map, &options).map_err(failure)?);
        self.rasters.borrow_mut().insert(key, Rc::clone(&painted));
        Ok(painted)
    }
}

#[derive(Default)]
pub struct Parks {
    loaded: Vec<(String, Rc<Loaded>)>,
    definitions: Option<Rc<Definitions>>,
}

impl Parks {
    /// The park a request's `refs` name, loaded on first use.
    pub fn get(&mut self, refs: &Value) -> Result<Rc<Loaded>, Failure> {
        let park = refs.get("park").cloned().unwrap_or(Value::Null);
        let key = format!("{park}|{}|{}", refs.get("still_track").unwrap_or(&Value::Null), refs.get("large_scenery").unwrap_or(&Value::Null));
        if let Some((_, found)) = self.loaded.iter().find(|(k, _)| *k == key) {
            return Ok(Rc::clone(found));
        }
        let opened = Rc::new(Loaded::open(refs)?);
        if self.loaded.len() >= 4 {
            self.loaded.remove(0);
        }
        self.loaded.push((key, Rc::clone(&opened)));
        Ok(opened)
    }

    /// The spots and shows of the park profiles, as the companion module holds them.
    pub fn definitions(&mut self) -> Result<Rc<Definitions>, Failure> {
        if self.definitions.is_none() {
            let loaded = profiles::load(&profiles::profile_dir(), true).map_err(failure)?;
            self.definitions = Some(Rc::new(profiles::definitions(&loaded).map_err(failure)?));
        }
        self.definitions.clone().ok_or_else(|| failure("no definitions"))
    }
}
