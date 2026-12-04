//! The `mksequence` command line for a plain build: a playlist into a sequence folder, then what it made, park
//! by park.

use std::io::Write;
use std::path::Path;

use parkdata::pyjson;
use routes::events::cue_text;
use serde_json::Value;

use crate::assets::Assets;
use crate::build::{build, Built, Request};
use crate::cli::{self, Arg, Nargs, Outcome, Parsed, Spec, Type};
use crate::defaults::{Layout, Table};
use crate::error::{Error, Result};
use crate::park::Park;
use crate::text::{percent_g, truthy};

const DESCRIPTION: &str = "Build a title sequence (script.txt and the parks) for OpenRCT2 from a playlist of parks and the views to show in each.";

/// Options this command line reads but leaves to the install and live tasks.
const LATER: [(&str, &str); 14] = [
    ("install_built", "--install-built"),
    ("live_build", "--live-build"),
    ("live_export", "--live-export"),
    ("live_import", "--live-import"),
    ("live_add", "--live-add"),
    ("live_new_parks", "--live-new-parks"),
    ("gallery_details", "--gallery-details"),
    ("live_new", "--live-new"),
    ("live_copy", "--live-copy"),
    ("install", "--install"),
    ("force", "--force"),
    ("camera_log", "--camera-log"),
    ("to", "--to"),
    ("openrct2", "--openrct2"),
];

/// The `--user-dir` help, naming the folder the game uses by default.
pub fn user_dir_help() -> &'static str {
    // (a command line builds its parser once)
    Box::leak(format!("OpenRCT2 user directory (default: {})", parkdata::userdata::openrct2_dir().display()).into_boxed_str())
}

pub fn spec() -> Spec {
    let layouts: Vec<&'static str> = Layout::NAMES.to_vec();
    Spec::new("mksequence.py", DESCRIPTION)
        .positional("playlist", Nargs::ZeroOrOne, "the playlist (TOML); not with --install-built")
        .option(Arg::value(&["--install-built"], "install_built", "RESULT_JSON").help("install a build made earlier (<out>/<name>.result.json) without building again; editor views in the store stay there and keep playing"))
        .option(Arg::value(&["--live-build"], "live_build", "SEQUENCE").help("build the installed playlist of that title sequence name for the running game (the game starts this: screensaver.build); the result goes to <user dir>/screensaver/build/live"))
        .option(Arg::value(&["--live-export"], "live_export", "SEQUENCE").help("export the installed playlist of that title sequence name to a bundle (--to) for the running game (it starts this: screensaver.exportPlaylist); the result goes to task-export.json in <user dir>/screensaver/live"))
        .option(Arg::value(&["--to"], "to", "FILE").help("with --live-export: the bundle to write; with --live-copy: the new playlist file"))
        .option(Arg::value(&["--live-import"], "live_import", "BUNDLE").help("import a playlist bundle and build it for the running game (it starts this: screensaver.importPlaylist); results in task-import.json and build-<sequence>.json"))
        .option(Arg::value(&["--live-add"], "live_add", "SEQUENCE").help("add a park (--park) to the installed playlist of that title sequence name and build it, for the running game (it starts this: screensaver.addPark); results in task-add.json and build-<sequence>.json"))
        .option(Arg::value(&["--park"], "park", "FILE").help("with --live-add: the park file or download to add"))
        .option(Arg::value(&["--park-list"], "park_list", "FILE").help("with --live-add: a text file of park files or downloads to add, one path per line (the game's gallery writes it)"))
        .option(Arg::value(&["--live-new-parks"], "live_new_parks", "FILE").help("make a new playlist (--to, named after the file) of the parks listed in a text file, one path per line, for the running game (screensaver.newPlaylist with the gallery's picks); the result goes to task-new.json"))
        .option(Arg::value(&["--gallery-details"], "gallery_details", "FILE").help("read the parks listed in a text file, one path per line, for the game's gallery pane (builders, scripts, event views): <user dir>/screensaver/live/gallery-details.json"))
        .option(Arg::value(&["--openrct2"], "openrct2", "EXE").help("with --live-new and --live-add: the OpenRCT2 executable that converts RCT1 and RCT2 saves (the game passes its own)"))
        .option(Arg::value(&["--live-new"], "live_new", "FOLDER").help("make a new playlist of the parks in a folder and build it, for the running game (it starts this: screensaver.newPlaylist); results in task-new.json and build-<sequence>.json"))
        .option(Arg::value(&["--live-copy"], "live_copy", "SEQUENCE").help("copy the installed playlist of that title sequence name to a new playlist file (--to; named after it) and build it, for the running game (it starts this: screensaver.copyPlaylist); results in task-copy.json and build-<sequence>.json"))
        .option(Arg::value(&["-o", "--out"], "out", "OUT").default("build/sequence").help("output directory (default: build/sequence)"))
        .option(Arg::value(&["--seed"], "seed", "SEED").typed(Type::Int).help("seed for order = 'shuffle'"))
        .option(Arg::value(&["--layout"], "layout", "LAYOUT").choices(&layouts).help("overrides the playlist's layout (default: plugin)"))
        .option(Arg::flag(&["--install"], "install").help("install into OpenRCT2's user directory"))
        .option(Arg::value(&["--user-dir"], "user_dir", "USER_DIR").help(user_dir_help()))
        .option(Arg::flag(&["--force"], "force").help("install even if OpenRCT2 appears to be running"))
        .option(Arg::value(&["--cache"], "cache", "DIR").help("keep each resolved park here and take unchanged ones from it on the next build, so editing one park rebuilds that park alone (the settings page uses one)"))
        .option(Arg::flag(&["--ignore-edits"], "ignore_edits").help("play the playlist's own or generated views: views from the editor are still moved into the views file, but not used"))
        .option(Arg::flag(&["--ignore-live"], "ignore_live").help("build without the game's live file (edits saved in the screensaver mode's view editor, <user dir>/screensaver/live; tools/bakelive.py writes them into the playlist)"))
        .option(Arg::flag(&["--ignore-profiles"], "ignore_profiles").help("build without the parks' profiles (parks/*.toml), e.g. while tuning the generator"))
        .option(Arg::flag(&["--camera-log"], "camera_log").help("have the plugin log every view, pan and angle/zoom change with its time (read the game's log with tools/cameralog.py); installs without it turn it off"))
        .option(Arg::flag(&["--route"], "route").help("print each park's route metrics (how its views sit as a route for panning: length, turns, bends, sweeps); always in <sequence>.scores.json"))
        .option(Arg::flag(&["--animations"], "animations").help("list each park's companion animations (with animations = true): trigger, cue, profile changes, which view shows each; always in <sequence>.scores.json; change one in the park's profile with [animation.\"<name>\"]"))
        .option(Arg::append(&["--set"], "set", "OPTION=VALUE").help("override a [views] option for this build (value in TOML syntax, e.g. --set pan=0.5)"))
}

/// The `mksequence` command line (a plain build; the install and live tasks are not part of this port).
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let spec = spec();
    let parsed = match spec.parse(args) {
        Outcome::Run(p) => p,
        Outcome::Help(text) => return cli::finish(out, &text, 0),
        Outcome::Usage(text) => return cli::finish(err, &text, 2),
    };
    for (dest, flag) in LATER {
        if parsed.text(dest).is_some() || parsed.flag(dest) {
            let _ = writeln!(err, "error: {flag} is not supported by this build of the tool");
            return 2;
        }
    }
    let Some(playlist) = parsed.positionals().first() else {
        return match spec.error("a playlist is needed (or --install-built)") {
            Outcome::Usage(text) => cli::finish(err, &text, 2),
            _ => 2,
        };
    };
    match plain_build(&parsed, playlist, out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}

fn plain_build(parsed: &Parsed, playlist: &str, out: &mut dyn Write) -> Result<()> {
    let mut overrides = Table::new();
    for item in parsed.list("set") {
        overrides.extend(parkdata::profiles::parse_toml(item)?);
    }
    let user_dir = parsed.text("user_dir").map(Path::new);
    let assets = Assets::load()?;
    let mut request = Request::new(playlist, parsed.text("out").unwrap_or("build/sequence"));
    request.seed = parsed.int("seed");
    request.layout = parsed.text("layout");
    request.use_edits = !parsed.flag("ignore_edits");
    request.overrides = Some(&overrides);
    request.use_profiles = !parsed.flag("ignore_profiles");
    request.cache_dir = parsed.text("cache");
    request.use_live = !parsed.flag("ignore_live");
    request.user_dir = user_dir;
    let result = build(&assets, &request, None, out)?;
    report(&result, parsed.flag("route"), parsed.flag("animations"), out)
}

fn live_line(live: &Value) -> String {
    let count = |key: &str| live.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let names = |key: &str| live.get(key).and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    if count("views") > 0 {
        parts.push(format!("views of {} park(s)", count("views")));
    }
    if count("resets") > 0 {
        parts.push(format!("{} reset(s)", count("resets")));
    }
    if count("props") > 0 {
        parts.push(format!("properties {}", names("props")));
    }
    if live.get("order").is_some_and(truthy) {
        parts.push("park order".to_owned());
    }
    format!("live edits from the game applied ({}); bake them into the playlist with tools/bakelive.py", parts.join(", "))
}

fn number(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

fn animation_line(a: &Value) -> Result<String> {
    let cue = |key: &str| -> Result<Option<String>> {
        match a.get(key) {
            Some(Value::Object(c)) if !c.is_empty() => Ok(Some(cue_text(c)?)),
            _ => Ok(None),
        }
    };
    let tiles = a.get("box").and_then(Value::as_array).map(|b| b.iter().map(crate::text::python_str).collect::<Vec<_>>().join(",")).unwrap_or_default();
    let z = match a.get("z") {
        Some(v) if !v.is_null() => format!(" z {}", number(Some(v)) as i64),
        _ => String::new(),
    };
    let cue_part = match (cue("used")?, cue("cue")?) {
        (Some(used), _) => format!("; cue {used}"),
        (None, Some(c)) => format!("; cue {c} (off)"),
        _ => "; no cue".to_owned(),
    };
    let changed = match a.get("changed").filter(|c| truthy(c)) {
        Some(c) => format!("; profile {}", pyjson::dumps(c)),
        None => String::new(),
    };
    Ok(format!(
        "  animation {} ({}): tiles {}{}{}{}; {}",
        pyjson::dumps(a.get("name").unwrap_or(&Value::Null)),
        a.get("companion").map(crate::text::python_str).unwrap_or_default(),
        tiles,
        z,
        cue_part,
        changed,
        a.get("status").map(crate::text::python_str).unwrap_or_default()
    ))
}

fn park_report(park: &Park, route: bool, animations: bool, out: &mut dyn Write) -> Result<()> {
    let views: Vec<String> = park.views.iter().map(|v| format!("({},{} r{})", percent_g(v.x), percent_g(v.y), v.rotation.unwrap_or(0))).collect();
    let file: String = park.file_name.clone();
    writeln!(out, "{:<34} {} view(s) [{}] {}", file, park.views.len(), park.source, views.join(", "))?;
    if let Some(profile) = &park.profile {
        writeln!(out, "  profile: parks/{profile}.toml")?;
    }
    for warning in &park.warnings {
        writeln!(out, "  warning: {warning}")?;
    }
    let close: Vec<_> = park.pans.iter().filter(|q| q.overview != Some(true)).collect();
    if !close.is_empty() {
        let over = close.iter().filter(|q| q.over).count();
        let mut fastest = close[0];
        for q in &close[1..] {
            if q.speed as f64 / q.tolerance as f64 > fastest.speed as f64 / fastest.tolerance as f64 {
                fastest = q;
            }
        }
        let stretched = if park.stretched.0 > 0 { format!("; {} stretched, +{:.1} s", park.stretched.0, park.stretched.1) } else { String::new() };
        let beads = if park.beads.0 > 0 { format!("; {} over the bead band, {} beads", park.beads.0, park.beads.1) } else { String::new() };
        let nudged = if park.nudged > 0 { format!("; {} nudged", park.nudged) } else { String::new() };
        writeln!(
            out,
            "  pans: {}, {} over the speed tolerance (fastest {} px/s at zoom {}, tolerance {}){}{}{}",
            close.len(),
            over,
            fastest.speed,
            fastest.zoom,
            fastest.tolerance,
            stretched,
            beads,
            nudged
        )?;
    }
    if park.rides > 0 || !park.variants.is_empty() {
        let rides = if park.rides > 0 { format!("{} ride pan{}", park.rides, if park.rides != 1 { "s" } else { "" }) } else { String::new() };
        let between = if park.rides > 0 && !park.variants.is_empty() { "; " } else { "" };
        let variants = if park.variants.is_empty() {
            String::new()
        } else {
            format!("{} alternative order{}", park.variants.len(), if park.variants.len() != 1 { "s" } else { "" })
        };
        writeln!(out, "  {rides}{between}{variants}")?;
    }
    if let Some(t) = park.timing.as_ref().filter(|t| truthy(t)) {
        let (still, moving) = (number(t.get("still")), number(t.get("moving")));
        let dropped = t.get("dropped").and_then(Value::as_array).map_or(0, Vec::len);
        let cap = if dropped > 0 { format!("; dropped {} for the {:.0} s cap", dropped, number(t.get("cap"))) } else { String::new() };
        writeln!(out, "  timing: {:.0} s still + {:.0} s moving = {:.0} s{}", still, moving, still + moving, cap)?;
    }
    if let (Some(r), true) = (&park.route, route) {
        writeln!(
            out,
            "  route: {} tiles (shortest {}), {} turns, {} zoom changes ({} levels), bends {} straight/{} bend/{} reverse, {} straight runs, {} double reversals, sweep {:.2}",
            r.length, r.shortest, r.turns, r.zooms, r.zoom_steps, r.headings.straight, r.headings.bend, r.headings.reverse, r.straight_runs, r.double_reversals, r.sweep
        )?;
    }
    if animations {
        for a in &park.animations {
            writeln!(out, "{}", animation_line(a)?)?;
        }
    }
    Ok(())
}

/// Prints what a finished build made: the live edits applied, each park's views and metrics, the companions.
pub fn report(result: &Built, route: bool, animations: bool, out: &mut dyn Write) -> Result<()> {
    if let Some(live) = &result.live {
        writeln!(out, "{}", live_line(live))?;
    }
    for park in &result.parks {
        park_report(park, route, animations, out)?;
    }
    for written in &result.companions {
        let meta = &written.meta;
        writeln!(
            out,
            "companion {} {} ({}, {}) for {}",
            meta.name,
            meta.version,
            meta.kind.as_deref().unwrap_or("None"),
            written.file,
            written.parks.join(", ")
        )?;
    }
    writeln!(out, "wrote {} ({} layout)", result.dir, result.layout.name())?;
    Ok(())
}

/// A message for an option the build cannot take.
pub fn unsupported(flag: &str) -> Error {
    Error::value(format!("{flag} is not supported by this build of the tool"))
}
