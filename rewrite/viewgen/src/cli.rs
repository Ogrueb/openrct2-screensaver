//! The `districts` command line: points of interest and districts for each park of a playlist, drawn from above.

use std::io::Write;
use std::path::Path;

use parkdata::nedesigns::Catalogue;
use parkdata::parkinfo::display_name;
use parkdata::pytext;
use parkread::park::ParkFile;
use serde_json::{json, Map, Value};
use spots::pool;

use crate::draw::draw;
use crate::error::{Result, ViewError};
use crate::json::bounds_value;
use crate::options::ViewOptions;
use crate::points::{above_water, animation_points, spot_points, tower_points, Kind, Point};
use crate::watershed::districts_of;

const DESCRIPTION: &str = "Prototype of district detection for pan-based view generation: a park's points of interest and the districts they fall in, drawn flat from above and on the game's own renders, so the grouping can be judged without playing.";
const USAGE: &str = "usage: districts.py [-h] [-o OUT] [--set OPTION=VALUE] [--renders [DIR]]\n                    playlist\n";
const DEFAULT_RENDERS: &str = "build/drawviews/renders";

/// The district options in the order the Python lists them, with their defaults.
fn district_defaults() -> Vec<(&'static str, Value)> {
    vec![
        ("district_points", json!(24)),
        ("water_depth", json!(24)),
        ("district_smooth", json!(2.5)),
        ("district_persist", json!(0.7)),
        ("district_cliff", json!(4)),
        ("district_min", json!(3)),
        ("district_max", json!(0.4)),
        ("tower_height", json!(32)),
        ("tower_rise", json!(24)),
        ("tower_gap", json!(8)),
        ("tower_ring", json!(0.8)),
        ("tower_crown", json!(32)),
        ("tower_share", json!(0.6)),
        ("tower_merge", json!(4)),
    ]
}

/// The view options the stages read, at their defaults.
fn view_defaults() -> Map<String, Value> {
    let numbers: [(&str, Value); 38] = [
        ("count", json!(8)),
        ("cell", json!(32)),
        ("zoom_min", json!(-2)),
        ("zoom_max", json!(1)),
        ("park_time", json!(30.0)),
        ("base_views", json!(4)),
        ("view_time", json!(5.0)),
        ("overview_time", json!(1.0)),
        ("budget_tiles", json!(256)),
        ("min_score", json!(0.25)),
        ("count_cap", json!(0.9)),
        ("layer_gap", json!(0.5)),
        ("detail_span", json!(5)),
        ("activity", json!(0.5)),
        ("tie_margin", json!(0)),
        ("wide_limit", json!(0.5)),
        ("fill_window", json!(2.0)),
        ("fill_land", json!(0.3)),
        ("cover_share", json!(0.3)),
        ("floor_share", json!(0.5)),
        ("water_depth", json!(24)),
        ("fill_min", json!(0.5)),
        ("fill_power", json!(2.0)),
        ("angle_repeat", json!(0.5)),
        ("overview_lead", json!(2.0)),
        ("home_seen", json!(0.7)),
        ("home_gain", json!(0.25)),
        ("change_budget", json!(0.5)),
        ("tower_views", json!(2)),
        ("tower_fit", json!(0.8)),
        ("tower_close", json!(1)),
        ("tower_top", json!(0.15)),
        ("tower_fill", json!(0)),
        ("hide_own", json!(false)),
        ("hide_weighted", json!(false)),
        ("districts", json!(true)),
        ("screen", json!([1920, 1080])),
        ("angle_weights", json!([1, 1, 1, 1])),
    ];
    let words = [
        ("grid_anchor", "content"),
        ("track_activity", "all"),
        ("large_scenery", "tile"),
        ("aim", "spot"),
        ("falloff", "fixed"),
        ("rotation", "auto"),
    ];
    let mut table: Map<String, Value> = numbers.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    table.extend(words.into_iter().map(|(k, v)| (k.to_string(), json!(v))));
    table
}

/// What the command line asked for.
struct Arguments {
    playlist: String,
    out: String,
    sets: Vec<String>,
    renders: Option<String>,
}

enum Parsed {
    Run(Arguments),
    Help,
    Usage(String),
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

fn help_text() -> String {
    let mut text = String::from(USAGE);
    text.push('\n');
    for line in wrap(DESCRIPTION, 78) {
        text.push_str(&line);
        text.push('\n');
    }
    text.push_str("\npositional arguments:\n  playlist\n\noptions:\n  -h, --help            show this help message and exit\n  -o OUT, --out OUT\n");
    let entries = [
        ("--set OPTION=VALUE", "override a [views] or district option (TOML value)"),
        (
            "--renders [DIR]",
            "also draw the districts on drawviews.py's cached renders from this directory (default build/drawviews/renders; needs Pillow)",
        ),
    ];
    for (flag, help) in entries {
        let lines = wrap(help, 54);
        let head = format!("  {flag}");
        if head.len() < 23 {
            text.push_str(&format!("{head:<24}{}\n", lines[0]));
        } else {
            text.push_str(&format!("{head}\n{:24}{}\n", "", lines[0]));
        }
        for line in &lines[1..] {
            text.push_str(&format!("{:24}{line}\n", ""));
        }
    }
    text
}

fn parse(args: &[String]) -> Parsed {
    let mut playlist: Option<String> = None;
    let mut out = "build/districts".to_string();
    let mut sets = Vec::new();
    let mut renders = None;
    let mut stray: Vec<String> = Vec::new();
    let mut it = args.iter().peekable();
    let mut only_positional = false;
    while let Some(arg) = it.next() {
        let take = |it: &mut std::iter::Peekable<std::slice::Iter<String>>, name: &str| -> Result<String> {
            it.next().cloned().ok_or_else(|| ViewError::Input(format!("argument {name}: expected one argument")))
        };
        if only_positional || !arg.starts_with('-') || arg == "-" {
            if playlist.is_none() {
                playlist = Some(arg.clone());
            } else {
                stray.push(arg.clone());
            }
            continue;
        }
        let result: Result<()> = (|| {
            match arg.as_str() {
                "--" => only_positional = true,
                "-h" | "--help" => return Err(ViewError::Input(String::new())),
                "-o" | "--out" => out = take(&mut it, "-o/--out")?,
                "--set" => sets.push(take(&mut it, "--set")?),
                "--renders" => {
                    renders = Some(match it.peek() {
                        Some(next) if !next.starts_with('-') => take(&mut it, "--renders")?,
                        _ => DEFAULT_RENDERS.to_string(),
                    })
                }
                a if a.starts_with("--out=") => out = a["--out=".len()..].to_string(),
                a if a.starts_with("--set=") => sets.push(a["--set=".len()..].to_string()),
                a if a.starts_with("--renders=") => renders = Some(a["--renders=".len()..].to_string()),
                a if a.starts_with("-o") && !a.starts_with("--") => out = a[2..].to_string(),
                a => stray.push(a.to_string()),
            }
            Ok(())
        })();
        match result {
            Ok(()) => {}
            Err(ViewError::Input(m)) if m.is_empty() => return Parsed::Help,
            Err(e) => return Parsed::Usage(e.to_string()),
        }
    }
    match playlist {
        None => Parsed::Usage("the following arguments are required: playlist".to_string()),
        Some(_) if !stray.is_empty() => Parsed::Usage(format!("unrecognized arguments: {}", stray.join(" "))),
        Some(playlist) => Parsed::Run(Arguments { playlist, out, sets, renders }),
    }
}

/// `str(value)` as Python shows an option value.
fn show(value: &Value) -> String {
    match value {
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        other => parkdata::pyjson::dumps(other),
    }
}

fn slug(name: &str) -> String {
    parkdata::profiles::slug(name, 40)
}

fn input(e: impl std::fmt::Display) -> ViewError {
    ViewError::Input(e.to_string())
}

/// One park's points and districts.
struct Found {
    name: String,
    bounds: spots::bounds::Bounds,
    points: Vec<Point>,
    groups: Vec<Vec<usize>>,
    basins: usize,
    image: Option<(String, i64, i64)>,
}

fn tool(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<i32> {
    let args = match parse(args) {
        Parsed::Run(a) => a,
        Parsed::Help => {
            write!(out, "{}", help_text()).map_err(input)?;
            return Ok(0);
        }
        Parsed::Usage(message) => {
            writeln!(err, "{USAGE}districts.py: error: {message}").map_err(input)?;
            return Ok(2);
        }
    };
    if args.renders.is_some() {
        // the renders are composited with Pillow, which this port does not have
        writeln!(err, "ModuleNotFoundError: No module named 'PIL'").map_err(input)?;
        return Ok(1);
    }
    let text = String::from_utf8(parkdata::pytext::read_file(&args.playlist).map_err(input)?).map_err(input)?;
    let playlist: Value = serde_json::to_value(text.parse::<toml::Table>().map_err(input)?).map_err(input)?;
    let base_dir = Path::new(&pytext::abspath(&args.playlist)).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut overrides = Map::new();
    for item in &args.sets {
        let (k, v) = item.split_once('=').unwrap_or((item, ""));
        let table = format!("v = {v}").parse::<toml::Table>().map_err(input)?;
        let value = table.get("v").ok_or_else(|| input("no value"))?;
        overrides.insert(k.trim().to_string(), serde_json::to_value(value).map_err(input)?);
    }
    let mut defaults = view_defaults();
    for (k, v) in district_defaults() {
        defaults.insert(k.to_string(), v);
    }
    if let Some(Value::Object(views)) = playlist.get("views") {
        defaults.extend(views.clone());
    }
    defaults.extend(overrides);
    let entries: Vec<Value> = playlist.get("park").and_then(Value::as_array).cloned().unwrap_or_default();
    std::fs::create_dir_all(&args.out).map_err(input)?;
    let catalogue = Catalogue::shipped();
    let mut found: Vec<Found> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let file = entry.get("file").and_then(Value::as_str).ok_or_else(|| input("park entry without a file"))?;
        let path = pytext::join(&base_dir, file);
        let member_name = entry.get("member").and_then(Value::as_str);
        let (member, bytes) = parkdata::parkinfo::read_park_bytes(&path, member_name).map_err(input)?;
        let park = ParkFile::parse(&bytes).map_err(input)?;
        let report = serde_json::to_value(park.report("").map_err(input)?).map_err(input)?;
        let saved_name = report
            .pointer("/park/name")
            .and_then(Value::as_str)
            .ok_or_else(|| input("the park chunk could not be read"))?
            .to_string();
        let name = match entry.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None => display_name(&catalogue, &saved_name, &path, Some(&member), None).map_err(input)?.0,
        };
        let saved = park.interface().map_err(input)?.ok_or_else(|| input("the park has no interface chunk"))?;
        let mut map = crate::source::load_map(&park, None, false)?;
        let depth = crate::options::DistrictOptions::from_json(&Value::Object(defaults.clone()))?.water_depth;
        above_water(&mut map, depth)?;
        let mut opts = defaults.clone();
        if let Some(Value::Object(views)) = entry.get("views") {
            opts.extend(views.clone());
        }
        opts.insert("saved_rotation".into(), json!(saved.rotation));
        let opts = Value::Object(opts);
        let view_opts = ViewOptions::from_json(&opts)?;
        map.assume_open_map();
        let Some(pool) = pool::build(&map, &view_opts.spots)? else {
            continue;
        };
        let mut points = spot_points(&pool, &map, &view_opts)?;
        points.extend(tower_points(&map, &view_opts.detect)?);
        points.extend(animation_points(&[]));
        let districts = districts_of(&points, &map, &pool.bounds, &view_opts.detect)?;
        let file_name = format!("{:02}-{}.png", index + 1, slug(&name));
        let image = draw(&pool.bounds, &map, &pool.detailed, &points, &districts.groups, &districts.tiles);
        std::fs::write(pytext::join(&args.out, &file_name), image.png().map_err(input)?).map_err(input)?;
        let b = &pool.bounds;
        let count = |kind: Kind| points.iter().filter(|p| p.kind == kind).count();
        let sizes: Vec<String> = districts.groups.iter().map(|g| g.len().to_string()).collect();
        writeln!(
            out,
            "{:<28} box {:>3}x{:<3} points {:>2} ({} spots, {} towers, {} animations)  districts {} ({}) from {} basins",
            name,
            b.x1 - b.x0 + 1,
            b.y1 - b.y0 + 1,
            points.len(),
            count(Kind::Spot),
            count(Kind::Tower),
            count(Kind::Animation),
            districts.groups.len(),
            sizes.join(", "),
            districts.basins
        )
        .map_err(input)?;
        for p in points.iter().filter(|p| p.kind == Kind::Tower) {
            writeln!(
                out,
                "  tower at ({}, {}): {} steps tall over {} tiles, zoom {}",
                p.x,
                p.y,
                p.height.unwrap_or(0),
                p.tiles.unwrap_or(0),
                p.zoom
            )
            .map_err(input)?;
        }
        found.push(Found {
            name,
            bounds: pool.bounds.clone(),
            points,
            groups: districts.groups,
            basins: districts.basins,
            image: Some((file_name, image.w, image.h)),
        });
    }
    let options: Map<String, Value> =
        district_defaults().iter().map(|(k, _)| ((*k).to_string(), defaults.get(*k).cloned().unwrap_or(Value::Null))).collect();
    let parks: Vec<Value> = found
        .iter()
        .map(|f| {
            json!({"name": f.name, "bounds": bounds_value(&f.bounds), "points": f.points, "districts": f.groups, "basins": f.basins})
        })
        .collect();
    let report = json!({"options": options, "parks": parks});
    std::fs::write(pytext::join(&args.out, "districts.json"), parkdata::pyjson::dumps_indent(&report, 1)).map_err(input)?;
    let option_text: Vec<String> = options.iter().map(|(k, v)| format!("{k}={}", show(v))).collect();
    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><title>Districts</title>\
         <style>body{background:#111;color:#ddd;font:14px sans-serif;margin:20px}\
         img{max-width:100%;image-rendering:pixelated}h2{margin:30px 0 4px}p{margin:0 0 8px;color:#aaa}</style>\
         <h1>District detection</h1><p>Ground tinted by district. Discs: points of interest, sized by score, \
         colored by district; a white ring marks a tower, a white dot a scripted animation. \
         White cross (top-down): the overview's center. Options: ",
    );
    html.push_str(&option_text.join(", "));
    html.push_str("</p>");
    for f in &found {
        let Some((file, w, h)) = &f.image else { continue };
        let sizes: Vec<String> = f.groups.iter().map(|g| g.len().to_string()).collect();
        html.push_str(&format!(
            "<h2>{}</h2><p>{}\u{d7}{} tiles, {} points, {} districts ({}) from {} basins</p><img src=\"{}\" width={} height={}>",
            f.name,
            f.bounds.x1 - f.bounds.x0 + 1,
            f.bounds.y1 - f.bounds.y0 + 1,
            f.points.len(),
            f.groups.len(),
            sizes.join(", "),
            f.basins,
            file,
            w,
            h
        ));
    }
    std::fs::write(pytext::join(&args.out, "index.html"), html).map_err(input)?;
    writeln!(out, "wrote {}", pytext::join(&args.out, "index.html")).map_err(input)?;
    Ok(0)
}

/// Runs the tool with the arguments after its name; returns the exit status.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match tool(args, out, err) {
        Ok(status) => status,
        Err(e) => {
            let _ = writeln!(err, "districts.py: {e}");
            1
        }
    }
}
