//! `perfrun sample` and `perfrun baseline`: a playlist of parks spread over simulation size, and a kept report.

use std::fs;
use std::io::Write;
use std::path::Path;

use parkdata::nedesigns::Catalogue;
use parkdata::{pyjson, pytext};
use parkread::park::ParkFile;
use serde::Serialize;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::run::repo_root;

const CHUNK_PARK: u32 = 6;
const CHUNK_TILES: u32 = 0x30;
const CHUNK_RIDES: u32 = 0x32;
const KIND_MASK: u8 = 0x3C;
const HIDDEN: u8 = 0x30;
const LAST_ON_TILE: u8 = 0x80;
const RECORD: usize = 16;

const SURVEY_VIEWS: &str = "[views]
# Survey: an overview and four close-ups from zoom -2 to 1, held still and cut, 15 s each.
method = \"spots\"
count = 5
base_views = 5
park_time = 75.0
view_time = 15.0
overview_time = 0.0
overview_lead = 0.0
zoom_min = -2
zoom_max = 1
motion = \"static\"
pan = 0
park_cap = 600
";

/// Simulation and drawn size of a park, read from the file (no game needed).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParkSize {
    pub file: String,
    pub member: String,
    pub name: String,
    pub guests: i64,
    pub vehicles: i64,
    pub rides: i64,
    pub simulation: i64,
    pub map: (i64, i64),
    #[serde(rename = "builtTiles")]
    pub built_tiles: i64,
    pub elements: i64,
}

fn missing(what: &str) -> Error {
    Error::value(format!("the park has no {what} chunk"))
}

/// Reads a park (of a zip, `member`) for its guests, ride vehicles, rides and drawn tiles.
pub fn park_size(catalogue: &Catalogue, path: &str, member: Option<&str>) -> Result<ParkSize> {
    let (member, data) = parkdata::parkinfo::read_park_bytes(path, member)?;
    let park = ParkFile::parse(&data)?;
    let info = parkread::park::read_park_section(park.chunk(CHUNK_PARK).ok_or_else(|| missing("park"))?, park.header.target)?;
    let vehicles = park.vehicles()?.ok_or_else(|| missing("entities"))?.len() as i64;
    let rides = match park.chunk(CHUNK_RIDES) {
        Some(mut cursor) => i64::from(cursor.array_header()?.count),
        None => 0,
    };
    let mut tiles = park.chunk(CHUNK_TILES).ok_or_else(|| missing("tile"))?;
    let (width, height, count) = (tiles.u32()?, tiles.u32()?, tiles.u32()?);
    let raw = tiles.take(u64::from(count) * RECORD as u64);
    let (mut tile, mut last, mut built, mut elements) = (0usize, None, 0i64, 0i64);
    for index in 0..count as usize {
        let at = |offset: usize| raw.get(index * RECORD + offset).copied().ok_or_else(|| Error::value("index out of range"));
        let (kind, flags) = (at(0)?, at(1)?);
        if kind & KIND_MASK != 0 && flags & HIDDEN == 0 {
            at(2)?;
            at(3)?;
            if last != Some(tile) {
                built += 1;
                last = Some(tile);
            }
            elements += 1;
        }
        if flags & LAST_ON_TILE != 0 {
            tile += 1;
        }
    }
    let name = parkdata::parkinfo::display_name(catalogue, &info.name, path, Some(&member), None)?.0;
    let guests = i64::from(info.guests_in_park);
    Ok(ParkSize {
        file: path.to_owned(),
        member,
        name,
        guests,
        vehicles,
        rides,
        simulation: guests + vehicles,
        map: (i64::from(width), i64::from(height)),
        built_tiles: built,
        elements,
    })
}

/// `count` items spread evenly over `key`'s rank, both ends included.
pub fn spread<T: Clone>(items: &[T], count: i64, key: impl Fn(&T) -> i64) -> Result<Vec<T>> {
    let mut items = items.to_vec();
    items.sort_by_key(|i| key(i));
    if items.len() as i64 <= count {
        return Ok(items);
    }
    if count == 1 {
        return Err(Error::value("division by zero"));
    }
    let mut picks: Vec<usize> = (0..count.max(0))
        .map(|i| ((i * (items.len() as i64 - 1)) as f64 / (count - 1) as f64).round_ties_even() as usize)
        .collect();
    picks.sort_unstable();
    picks.dedup();
    Ok(picks.into_iter().filter_map(|i| items.get(i).cloned()).collect())
}

/// The parks of a folder (`.park` and `.zip` files) or of a playlist, as `(path, member)`.
pub fn park_paths(source: &str) -> Result<Vec<(String, Option<String>)>> {
    if source.ends_with(".toml") {
        let text = String::from_utf8(fs::read(source)?).map_err(|e| Error::value(e.to_string()))?;
        let playlist: toml::Table = toml::from_str(&text)?;
        let base = pytext::abspath(source);
        let base = base.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
        let mut out = Vec::new();
        for park in playlist.get("park").and_then(toml::Value::as_array).into_iter().flatten() {
            let file = park.get("file").and_then(toml::Value::as_str).ok_or_else(|| Error::value("'file'"))?;
            let member = park.get("member").and_then(toml::Value::as_str).map(str::to_owned);
            out.push((pytext::normpath(&pytext::join(&base, file)), member));
        }
        return Ok(out);
    }
    let mut names: Vec<String> = fs::read_dir(source)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    Ok(names
        .into_iter()
        .filter(|n| {
            let lower = n.to_lowercase();
            lower.ends_with(".park") || lower.ends_with(".zip")
        })
        .map(|n| (pytext::join(source, &n), None))
        .collect())
}

/// `str.title()`.
fn title(text: &str) -> String {
    let mut out = String::new();
    let mut after_letter = false;
    for c in text.chars() {
        if c.is_alphabetic() && (c.is_lowercase() || c.is_uppercase()) {
            if after_letter {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            after_letter = true;
        } else {
            out.push(c);
            after_letter = false;
        }
    }
    out
}

/// `os.path.relpath(path, start)` on POSIX paths.
fn relpath(path: &str, start: &str) -> String {
    let (p, s) = (pytext::abspath(path), pytext::abspath(start));
    let p: Vec<&str> = p.split('/').filter(|x| !x.is_empty()).collect();
    let s: Vec<&str> = s.split('/').filter(|x| !x.is_empty()).collect();
    let common = p.iter().zip(&s).take_while(|(a, b)| a == b).count();
    let parts: Vec<&str> = std::iter::repeat("..").take(s.len() - common).chain(p[common..].iter().copied()).collect();
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

#[derive(Debug, Clone)]
pub struct SampleOptions {
    pub source: String,
    pub count: i64,
    pub out: String,
    pub survey_views: bool,
    pub scripts: bool,
}

/// Writes a playlist of `count` parks spread over simulation size, and the sizes of every park read.
pub fn sample(opts: &SampleOptions, out: &mut dyn Write) -> Result<i32> {
    let catalogue = Catalogue::shipped();
    let mut sizes: Vec<ParkSize> = Vec::new();
    for (path, member) in park_paths(&opts.source)? {
        match park_size(&catalogue, &path, member.as_deref()) {
            Ok(s) => {
                let name: String = s.name.chars().take(40).collect();
                let _ = writeln!(out, "{name:<40} guests {:>5} vehicles {:>4} tiles {:>6}", s.guests, s.vehicles, s.built_tiles);
                let _ = out.flush();
                sizes.push(s);
            }
            Err(e) => {
                // a park this reader can't parse is left out of the sample
                let _ = writeln!(out, "skipped {}: {e}", pytext::basename(&path));
                let _ = out.flush();
            }
        }
    }
    let picks = spread(&sizes, opts.count, |s| s.simulation)?;
    let target = pytext::abspath(&opts.out);
    let folder = target.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
    fs::create_dir_all(&folder)?;
    let stem = pytext::splitext(pytext::basename(&target)).0.to_owned();
    let mut lines: Vec<String> = vec![
        format!(
            "# Written by tools/perfrun.py sample: {} of {} parks spread over simulation size (guests + ride vehicles).",
            picks.len(),
            sizes.len()
        ),
        format!("name = \"RCT Screensaver Perf {}\"", title(&stem)),
        "order = \"playlist\"".into(),
        "layout = \"plugin\"".into(),
        "park_plugins = false".into(),
        format!("park_scripts = {}", if opts.scripts { "true" } else { "false" }),
        String::new(),
        if opts.survey_views { SURVEY_VIEWS.to_owned() } else { String::new() },
        String::new(),
    ];
    for s in &picks {
        let rel = relpath(&s.file, &folder).replace('\\', "/");
        lines.push("[[park]]".into());
        lines.push(format!("file = \"{rel}\""));
        if !s.member.is_empty() && s.file.to_lowercase().ends_with(".zip") {
            lines.push(format!("member = \"{}\"", s.member));
        }
        lines.push(format!(
            "# guests {}, ride vehicles {}, rides {}, map {}x{}, built tiles {}, elements {}",
            s.guests, s.vehicles, s.rides, s.map.0, s.map.1, s.built_tiles, s.elements
        ));
        lines.push(String::new());
    }
    fs::write(&target, lines.join("\n"))?;
    let sizes_path = format!("{}.sizes.json", pytext::splitext(&target).0);
    fs::write(sizes_path, pyjson::dumps_indent(&serde_json::to_value(&sizes)?, 1))?;
    let _ = writeln!(out, "wrote {target} ({} parks)", picks.len());
    Ok(0)
}

/// Keeps a run's `report.json` (less its details) as the suite's baseline, which later runs are compared with.
pub fn baseline(run: &str, suite: &str, out: &mut dyn Write) -> Result<i32> {
    let source = Path::new(run).join("report.json");
    if !source.exists() {
        return Err(Error::value(format!("no report.json in {run}")));
    }
    let dest = repo_root().join("perf").join("baselines").join(format!("{suite}.json"));
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut report: Value = serde_json::from_slice(&fs::read(&source)?)?;
    if let Value::Object(m) = &mut report {
        parkdata::pyval::remove(m, "details"); // the per-cell summaries are what a comparison needs
    }
    fs::write(&dest, pyjson::dumps_indent(&report, 1))?;
    let _ = writeln!(out, "baseline for {suite}: {}", dest.display());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_includes_both_ends() {
        let items: Vec<i64> = (0..10).collect();
        assert_eq!(spread(&items, 3, |i| *i).unwrap(), vec![0, 4, 9]);
        assert_eq!(spread(&items, 20, |i| *i).unwrap().len(), 10);
        assert!(spread(&items, 1, |i| *i).is_err());
    }

    #[test]
    fn titles_and_relative_paths() {
        assert_eq!(title("my-survey_x"), "My-Survey_X");
        assert_eq!(relpath("/a/b/c.park", "/a/d"), "../b/c.park");
    }
}
