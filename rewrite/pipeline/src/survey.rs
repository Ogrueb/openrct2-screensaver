//! A park library surveyed for rides the screensaver can follow: which parks have a moving ride with a run the
//! ride pans would use, and how big each park is.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use parkdata::pytext;
use parkdata::pyval::to_int;
use parkread::park::ParkFile;
use routes::parkscene::{track_data, RideInfo, RideScene, RideTable};
use routes::rides::ride_pans;
use routes::View;
use serde_json::{json, Value};
use spots::fill::Rasters;
use viewgen::pyround::round_to;

use crate::assets::Assets;
use crate::bounds::content_box;
use crate::cli::{self, Outcome};
use crate::defaults::{merged_defaults, Table};
use crate::error::{Error, Result};
use crate::text::{percent_g, python_repr, quoted, truthy};

const CHUNK_PARK: u32 = 6;

/// What one park offers: its size and the ride pans the generator would make there.
#[derive(Debug, Clone, PartialEq)]
pub struct Survey {
    pub name: String,
    pub file: String,
    pub map: (i64, i64),
    pub built_tiles: usize,
    pub elements: usize,
    pub moving_rides: usize,
    pub largest_ride: usize,
    /// The ride pans picked, as the overview's report holds them.
    pub rides: Vec<Value>,
    pub turned_down: Vec<Value>,
}

impl Survey {
    pub fn to_value(&self) -> Value {
        json!({
            "name": self.name, "file": self.file, "map": [self.map.0, self.map.1], "builtTiles": self.built_tiles,
            "elements": self.elements, "movingRides": self.moving_rides, "largestRide": self.largest_ride,
            "rides": self.rides, "turnedDown": self.turned_down,
        })
    }
}

/// Surveys one park (of a zip, `member`) under the generator options `opts`; `fill` paints the frame-fill
/// rasters the ride pans' fill gate reads.
pub fn survey(assets: &Assets, path: &str, member: Option<&str>, opts: &Table, fill: bool) -> Result<Survey> {
    let (member, data) = parkdata::parkinfo::read_park_bytes(path, member)?;
    let park = ParkFile::parse(&data)?;
    let saved_name = park.chunk(CHUNK_PARK).ok_or_else(|| Error::value("the park has no park chunk"))?.string()?;
    let name = parkdata::parkinfo::display_name(&assets.catalogue, &saved_name, path, Some(&member), None)?.0;
    let map = viewgen::source::load_map(&park, None, false)?;
    let track = track_data(&park)?.unwrap_or_default();
    let vehicles: Vec<[i64; 6]> = park.vehicles()?.unwrap_or_default().iter().map(|v| [v.0, v.1, v.2, v.3, v.4, v.5].map(i64::from)).collect();
    let moving: HashSet<i64> = vehicles.iter().filter(|v| v[4] != 0).map(|v| v[3]).collect();
    let mut tiles_of: BTreeMap<i64, BTreeSet<(i64, i64)>> = BTreeMap::new();
    for ((x, y, _), ride) in track.rides.iter() {
        tiles_of.entry(*ride).or_default().insert((*x, *y));
    }
    let wanted = to_int(opts.get("ride_tiles").ok_or_else(|| Error::value("missing option ride_tiles"))?)?;
    let mut candidates: Vec<usize> =
        tiles_of.iter().filter(|(ride, t)| moving.contains(ride) && t.len() as i64 >= wanted).map(|(_, t)| t.len()).collect();
    candidates.sort_unstable();
    let file = format!("{}{}", pytext::basename(path), if member.is_empty() { String::new() } else { format!("|{member}") });
    let mut found = Survey {
        name,
        file,
        map: (map.width, map.height),
        built_tiles: map.tiles.len(),
        elements: map.tiles.iter().map(|t| t.elements.len()).sum(),
        moving_rides: candidates.len(),
        largest_ride: candidates.last().copied().unwrap_or(0),
        rides: Vec::new(),
        turned_down: Vec::new(),
    };
    let bounds = spots::bounds::content_bounds(&map)?;
    let Some(bounds) = bounds.filter(|_| !candidates.is_empty()) else {
        return Ok(found);
    };
    let view_opts = viewgen::ViewOptions::from_json(&Value::Object(opts.clone()))?;
    let rasters: Option<Rasters> = if fill { Some(Rasters::paint(&map, &view_opts.spots)?) } else { None };
    let mut overview = routes::placement::blank_view();
    // int() truncates toward zero
    (overview.x, overview.y, overview.z) = (bounds.cx.trunc(), bounds.cy.trunc(), bounds.zm);
    overview.overview = Some(true);
    overview.hold = Some(1.0);
    let info: RideTable =
        park.rides()?.unwrap_or_default().into_iter().map(|(id, r)| (i64::from(id), RideInfo { status: i64::from(r.status), name: r.name })).collect();
    let scene = RideScene { map: &map, rides: &track.rides, pieces: &track.pieces, vehicles: &vehicles, info: &info, water: true };
    let ropts = routes::Opts::from_json(&Value::Object(opts.clone()))?;
    let area = content_box(&bounds);
    let views: Vec<View> = ride_pans(&mut [overview], &scene, Some(&area), &ropts, rasters.as_ref())?;
    let why = views.first().and_then(|v| v.why.as_ref());
    let list = |key: &str| why.and_then(|w| w.get(key)).and_then(Value::as_array).cloned().unwrap_or_default();
    found.rides = list("rides");
    found.turned_down = list("ridesTurnedDown");
    Ok(found)
}

fn number(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

fn whole(v: Option<&Value>) -> i64 {
    v.and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))).unwrap_or(0)
}

/// The table line of a survey: the park, its size, and the best ride run or why none was picked.
pub fn line(p: &Survey) -> String {
    let mut pick = match p.rides.first() {
        Some(run) => {
            let name = match run.get("name") {
                Some(Value::String(s)) if !s.is_empty() => quoted(s),
                Some(v) if truthy(v) => python_repr(v),
                _ => String::new(),
            };
            let direction = number(run.get("direction"));
            format!(
                "ride {} {}: run {} tiles, {} px, fill {:.2}, visible {:.2}, edge {:.2}, void {:.2}, direction {}{}, rot {}",
                whole(run.get("ride")),
                name,
                percent_g(number(run.get("run"))),
                whole(run.get("px")),
                number(run.get("fill")),
                number(run.get("visible")),
                number(run.get("edge")),
                number(run.get("void")),
                if direction >= 0.0 { "+" } else { "" },
                percent_g(direction),
                whole(run.get("rotation")),
            )
        }
        None => "no run".to_owned(),
    };
    if !p.turned_down.is_empty() {
        let mut failed: Vec<(String, i64)> = Vec::new();
        for d in &p.turned_down {
            if let Some(Value::Object(reasons)) = d.get("failed") {
                for (reason, n) in reasons {
                    match failed.iter_mut().find(|(r, _)| r == reason) {
                        Some(entry) => entry.1 += whole(Some(n)),
                        None => failed.push((reason.clone(), whole(Some(n)))),
                    }
                }
            }
        }
        // Counter.most_common: by count, descending, first seen first among equals
        failed.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        let reasons: Vec<String> = failed.iter().map(|(r, n)| format!("{r} {n}")).collect();
        pick.push_str(&format!("; {} turned down ({})", p.turned_down.len(), reasons.join(", ")));
    }
    let name: String = p.name.chars().take(40).collect();
    format!(
        "{:<40} {:>4}x{:<4} {:>6} tiles {:>7} elements {:>3} moving rides (largest {:>4})  {}",
        name, p.map.0, p.map.1, p.built_tiles, p.elements, p.moving_rides, p.largest_ride, pick
    )
}

/// The parks the command line names: a playlist's parks, a folder's `.park` and `.zip` files, or a file itself.
pub fn parks_of(args: &[String]) -> Result<Vec<(String, Option<String>)>> {
    let mut found = Vec::new();
    for item in args {
        if item.to_lowercase().ends_with(".toml") {
            let playlist = parkdata::profiles::parse_toml(&String::from_utf8_lossy(&parkdata::pytext::read_file(item)?))?;
            let base = Path::new(&pytext::abspath(item)).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(Value::Array(entries)) = playlist.get("park") {
                for entry in entries {
                    let file = entry.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))?;
                    found.push((pytext::join(&base, file), entry.get("member").and_then(Value::as_str).map(str::to_owned)));
                }
            }
        } else if Path::new(item).is_dir() {
            let mut names: Vec<String> = fs::read_dir(item)?.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<_>>()?;
            // sorted() compares code points, as str does here
            names.sort();
            for n in names {
                let lower = n.to_lowercase();
                if lower.ends_with(".park") || lower.ends_with(".zip") {
                    found.push((pytext::join(item, &n), None));
                }
            }
        } else {
            found.push((item.clone(), None));
        }
    }
    Ok(found)
}

const DESCRIPTION: &str = "Survey a park library for rides the screensaver can follow: which parks have a moving ride with a run that tools/mksequence.py's ride_pans would pan along, and how big each park is, for picking test parks. Reads the parks directly (no game needed).";

fn spec() -> cli::Spec {
    use cli::{Arg, Nargs};
    cli::Spec::new("ridesurvey.py", DESCRIPTION)
        .option(Arg::value(&["-o", "--out"], "out", "OUT").default("build/ridesurvey.txt"))
        .option(Arg::flag(&["--no-fill"], "no_fill").help("skip the frame-fill rasters (faster; no ride_fill gate)"))
        .option(Arg::append(&["--set"], "set", "OPTION=VALUE").help("a [views] option (TOML value)"))
        .positional("parks", Nargs::OneOrMore, "a playlist .toml, park files, zips or folders")
}

/// The `ridesurvey` command line: writes the table and its JSON report and prints the table as it goes.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parsed = match spec().parse(args) {
        Outcome::Run(p) => p,
        Outcome::Help(text) => return cli::finish(out, &text, 0),
        Outcome::Usage(text) => return cli::finish(err, &text, 2),
    };
    match survey_all(&parsed, out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}

fn survey_all(parsed: &cli::Parsed, out: &mut dyn Write) -> Result<()> {
    let assets = Assets::load()?;
    let out_path = parsed.text("out").unwrap_or("build/ridesurvey.txt").to_owned();
    let mut overrides = Table::new();
    for item in parsed.list("set") {
        overrides.extend(parkdata::profiles::parse_toml(item)?);
    }
    let opts = merged_defaults(None, Some(&overrides));
    if let Some(dir) = Path::new(&pytext::abspath(&out_path)).parent() {
        fs::create_dir_all(dir)?;
    }
    let mut table = fs::File::create(&out_path)?;
    let mut results: Vec<Value> = Vec::new();
    for (path, member) in parks_of(parsed.positionals())? {
        let start = Instant::now();
        let (mut record, text) = match survey(&assets, &path, member.as_deref(), &opts, !parsed.flag("no_fill")) {
            Ok(found) => (found.to_value(), line(&found)),
            Err(e) => {
                let base = pytext::basename(&path).to_owned();
                let shown: String = base.chars().take(40).collect();
                (json!({"name": base, "file": base, "error": e.to_string()}), format!("{shown:<40} ERROR {e}"))
            }
        };
        if let Value::Object(map) = &mut record {
            map.insert("seconds".into(), json!(round_to(start.elapsed().as_secs_f64(), 1)));
        }
        results.push(record);
        writeln!(out, "{text}")?;
        out.flush()?;
        writeln!(table, "{text}")?;
    }
    let report = format!("{}.json", pytext::splitext(&out_path).0);
    fs::write(report, parkdata::pyjson::dumps_indent(&Value::Array(results.clone()), 1))?;
    writeln!(out, "wrote {} ({} parks)", out_path, results.len())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_park_without_a_run_says_so() {
        let found = Survey {
            name: "Park".into(),
            file: "p.park".into(),
            map: (100, 120),
            built_tiles: 5,
            elements: 9,
            moving_rides: 0,
            largest_ride: 0,
            rides: Vec::new(),
            turned_down: Vec::new(),
        };
        assert_eq!(line(&found), format!("{:<40} {:>4}x{:<4} {:>6} tiles {:>7} elements {:>3} moving rides (largest {:>4})  no run", "Park", 100, 120, 5, 9, 0, 0));
    }

    #[test]
    fn reasons_turned_down_are_counted() {
        let mut found = Survey {
            name: "P".into(),
            file: "p".into(),
            map: (1, 1),
            built_tiles: 0,
            elements: 0,
            moving_rides: 0,
            largest_ride: 0,
            rides: Vec::new(),
            turned_down: vec![json!({"failed": {"fill": 1, "edge": 2}}), json!({"failed": {"edge": 1}})],
        };
        assert!(line(&found).ends_with("no run; 2 turned down (edge 3, fill 1)"));
        found.turned_down.clear();
        assert!(line(&found).ends_with("no run"));
    }
}
