//! What the game's gallery shows of a park beyond its picture, read in the background.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use parkdata::companions::{animation_spots, find, metadata, SpotQuery};
use parkdata::livefile;
use parkdata::parkinfo::{display_name, download_authors, read_park_bytes};
use parkread::park::ParkFile;
use pipeline::assets::Assets;
use pipeline::resolve::all_track;
use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::error::{Error, Result};
use crate::fsutil::{read_json, read_utf8, write_json_atomic};

pub const DETAILS_FILE: &str = "gallery-details.json";
/// 2: the built area.
pub const DETAILS_VERSION: i64 = 2;

const CHUNK_PARK: u32 = 6;
const CHUNK_STORAGE: u32 = 0x38;

/// What the gallery shows of one park.
#[derive(Debug, Serialize, PartialEq)]
pub struct Details {
    pub builders: Vec<String>,
    /// The companions the park ships.
    pub scripts: Vec<String>,
    /// The animation spots and shows those offer.
    pub events: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The tiles of the content box, `[x, y]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub built: Option<[i64; 2]>,
}

/// What the gallery shows of a park: its builders, the companions it ships, the events they offer, its built
/// area. An RCT save has only its builders.
pub fn gallery_park_details(assets: &Assets, path: &str) -> Result<Details> {
    let catalogue = &assets.catalogue;
    let released = |saved: Option<&str>| -> Result<Option<String>> {
        Ok(catalogue.match_download(path, saved)?.and_then(|ne| ne.released).filter(|r| !r.is_empty()))
    };
    let mut out = Details { builders: download_authors(catalogue, path, None, None)?, scripts: Vec::new(), events: 0, released: released(None)?, name: None, built: None };
    let low = path.to_lowercase();
    if !(low.ends_with(".park") || low.ends_with(".zip")) {
        return Ok(out);
    }
    let (member, data) = read_park_bytes(path, None)?;
    if data.len() < 36 {
        // (the header read of the Python's park loader fails first, in its own words)
        return Err(Error::value(format!(
            "unpack_from requires a buffer of at least 36 bytes for unpacking 36 bytes at offset 0 (actual buffer size is {})",
            data.len()
        )));
    }
    let park = ParkFile::parse(&data)?;
    let saved = park.chunk(CHUNK_PARK).ok_or_else(|| Error::value("the park has no park chunk"))?.string()?;
    out.name = Some(display_name(catalogue, &saved, path, Some(&member), None)?.0);
    out.builders = download_authors(catalogue, path, Some(&member), Some(&saved))?;
    if let Some(r) = released(Some(&saved))? {
        out.released = Some(r);
    }
    // the built area, as the preview renders frame it: the park size the pane filters and sorts by
    let map = viewgen::source::load_map(&park, None, false)?;
    if let Some(b) = spots::bounds::content_bounds(&map)? {
        out.built = Some([b.x1 - b.x0 + 1, b.y1 - b.y0 + 1]);
    }
    let entry = json!({"file": path});
    let found = find(&entry, "")?;
    if !found.is_empty() {
        let storage: Value = match park.chunk(CHUNK_STORAGE) {
            Some(mut chunk) => serde_json::from_str(&chunk.string()?)?,
            None => json!({}),
        };
        let track = all_track(&park)?;
        let names: BTreeSet<String> = found.iter().map(|c| metadata(&c.code, &c.label).map(|m| m.name)).collect::<parkdata::Result<_>>()?;
        let mut report = Vec::new();
        let query = SpotQuery { found: &found, storage: &storage, park_name: &saved, track: Some(&track), limit: None, overrides: &Value::Null };
        animation_spots(&assets.definitions, &query, Some(&mut report))?;
        let shows = assets
            .definitions
            .shows
            .values()
            .filter(|d| {
                let companion = d.get("companion").and_then(Value::as_str).unwrap_or_default();
                let park = d.get("park").filter(|p| !p.is_null());
                names.contains(companion) && park.is_none_or(|p| p.as_str() == Some(saved.as_str()))
            })
            .count();
        out.events = report.len() + shows;
        out.scripts = names.into_iter().collect();
    }
    Ok(out)
}

/// Reads the parks listed in a text file (one path per line) for the gallery pane: `live/gallery-details.json`,
/// written as the scan goes. Only new and changed files are read (by size and time). Returns the exit code.
pub fn gallery_details(assets: &Assets, list_file: &Path, user_dir: &Path, out: &mut dyn Write) -> Result<i32> {
    let text = read_utf8(list_file)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n").replace('\r', "\n");
    let paths: Vec<&str> = text.split('\n').map(parkdata::pytext::strip).filter(|l| !l.is_empty()).collect();
    let out_path = livefile::folder(Some(user_dir)).join(DETAILS_FILE);
    if let Some(dir) = out_path.parent() {
        fs::create_dir_all(dir)?;
    }
    let old: Map<String, Value> = match read_json(&out_path) {
        Some(Value::Object(m)) if m.get("detailsVersion").and_then(Value::as_i64) == Some(DETAILS_VERSION) => {
            m.get("parks").and_then(Value::as_object).cloned().unwrap_or_default()
        }
        _ => Map::new(),
    };
    let mut parks = Map::new();
    let mut todo: Vec<(&str, Value)> = Vec::new();
    for path in paths {
        let Ok(meta) = fs::metadata(path) else { continue };
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let stamp = json!([meta.len(), mtime]);
        match old.get(path) {
            Some(known) if known.get("stamp") == Some(&stamp) => {
                parks.insert(path.to_owned(), known.clone());
            }
            _ => todo.push((path, stamp)),
        }
    }
    let write = |parks: &Map<String, Value>, read: usize, done: bool| -> Result<()> {
        let data = json!({"detailsVersion": DETAILS_VERSION, "done": done, "left": todo.len() - read, "parks": parks});
        write_json_atomic(&out_path, &data, None, Duration::from_secs(5))
    };
    let (mut read, mut last) = (0usize, Instant::now());
    write(&parks, read, todo.is_empty())?;
    for (path, stamp) in &todo {
        let mut details = match gallery_park_details(assets, path) {
            Ok(d) => serde_json::to_value(d)?,
            Err(e) => json!({"builders": [], "scripts": [], "events": 0, "error": e.message()}), // an unreadable park is listed without details
        };
        if let Value::Object(m) = &mut details {
            m.insert("stamp".into(), stamp.clone());
        }
        parks.insert((*path).to_owned(), details);
        read += 1;
        if last.elapsed() > Duration::from_millis(1500) {
            write(&parks, read, false)?;
            last = Instant::now();
        }
    }
    write(&parks, read, true)?;
    writeln!(out, "gallery details: {} parks, {read} read", parks.len())?;
    Ok(0)
}
