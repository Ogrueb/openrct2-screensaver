//! The parks the cases refer to, kept between calls.

use std::collections::HashMap;

use parkread::park::ParkFile;
use serde_json::Value;
use spots::fill::Rasters;
use spots::scene::Map;

use crate::convert::{bad, plain, Fallible};

const KEPT: usize = 8;

pub struct Entry {
    key: String,
    pub map: Map,
    rasters: HashMap<String, Rasters>,
}

impl Entry {
    /// Paints the map for the given options (once per distinct options).
    pub fn paint(&mut self, pool_opts: &Value) -> Fallible<&Rasters> {
        let key = pool_opts.to_string();
        if !self.rasters.contains_key(&key) {
            let plain_opts = plain(pool_opts);
            let saved = plain_opts.get("saved_rotation").and_then(Value::as_u64).unwrap_or(0) as u32;
            let options = spots::Options::from_json(&plain_opts, saved)?;
            self.rasters.insert(key.clone(), Rasters::paint(&self.map, &options)?);
        }
        self.rasters.get(&key).ok_or_else(|| bad("no rasters"))
    }

    pub fn rasters(&self, pool_opts: &Value) -> Option<&Rasters> {
        self.rasters.get(&pool_opts.to_string())
    }
}

#[derive(Default)]
pub struct Session {
    entries: Vec<Entry>,
}

impl Session {
    /// The park a request's `refs` names, with its reweighings applied.
    pub fn park(&mut self, refs: &Value) -> Fallible<&mut Entry> {
        let park = refs.get("park").ok_or_else(|| bad("the case names no park"))?;
        let file = park.get("file").and_then(Value::as_str).ok_or_else(|| bad("the case names no park file"))?;
        let member = park.get("member").and_then(Value::as_str);
        let still = refs.get("still_track");
        let once = refs.get("large_scenery").and_then(Value::as_bool).unwrap_or(false);
        let key = format!("{file}|{member:?}|{still:?}|{once}");
        if let Some(i) = self.entries.iter().position(|e| e.key == key) {
            return Ok(&mut self.entries[i]);
        }
        if self.entries.len() >= KEPT {
            self.entries.clear();
        }
        let keep = still.map(|v| v.as_f64().ok_or_else(|| bad("still_track"))).transpose()?;
        let parkfile: ParkFile = viewgen::source::read_park(file, member)?;
        let map = viewgen::source::load_map(&parkfile, keep, once)?;
        self.entries.push(Entry { key, map, rasters: HashMap::new() });
        let last = self.entries.len() - 1;
        Ok(&mut self.entries[last])
    }
}
