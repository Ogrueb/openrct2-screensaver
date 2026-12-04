//! The `mksequence` command line: builds, installs and the tasks the game starts.

use std::io::Write;
use std::path::{Path, PathBuf};

use parkdata::livefile;
use parkdata::pytext::{abspath, splitext};
use pipeline::assets::Assets;
use pipeline::build::{build, load_built, Request};
use pipeline::build_cli::{report, spec};
use pipeline::cli::{self, Outcome, Parsed, Spec};
use pipeline::props::playlist_name;
use pipeline::Table;

use crate::edits::{pull_edits, pull_props};
use crate::error::{Error, Result};
use crate::gallery::gallery_details;
use crate::install::{built_from_result, install};
use crate::live::live_build;
use crate::parks::{live_add, live_copy, live_new, live_new_parks, read_park_list};
use crate::registry::check_installable;
use crate::transfer::{live_export, live_import};

/// Why the command line stops before it is done.
enum Stop {
    /// A mistake in the command line, with the usage text for standard error (status 2).
    Usage(String),
    Failed(Error),
}

impl<E: Into<Error>> From<E> for Stop {
    fn from(e: E) -> Stop {
        Stop::Failed(e.into())
    }
}

fn mistake(spec: &Spec, message: &str) -> Stop {
    match spec.error(message) {
        Outcome::Usage(text) => Stop::Usage(text),
        _ => Stop::Failed(Error::value(message)),
    }
}

fn asked<'a>(parsed: &'a Parsed, dest: &str) -> Option<&'a str> {
    parsed.text(dest).filter(|v| !v.is_empty())
}

/// The `mksequence` command line. Returns the process exit status.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let spec = spec();
    let parsed = match spec.parse(args) {
        Outcome::Run(p) => p,
        Outcome::Help(text) => return cli::finish(out, &text, 0),
        Outcome::Usage(text) => return cli::finish(err, &text, 2),
    };
    match dispatch(&spec, &parsed, out, err) {
        Ok(status) => status,
        Err(Stop::Usage(text)) => cli::finish(err, &text, 2),
        Err(Stop::Failed(e)) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}

fn dispatch(spec: &Spec, parsed: &Parsed, out: &mut dyn Write, err: &mut dyn Write) -> std::result::Result<i32, Stop> {
    let mut overrides = Table::new();
    for item in parsed.list("set") {
        overrides.extend(parkdata::profiles::parse_toml(item).map_err(Error::from)?);
    }
    // (the profiles and shows are read before the user folder is named, as the tool does when it starts)
    let assets = Assets::load().map_err(Error::from)?;
    let user_dir: PathBuf = asked(parsed, "user_dir").map_or_else(parkdata::userdata::openrct2_dir, PathBuf::from);
    if let (Some(dir), true) = (asked(parsed, "user_dir"), std::env::var_os("RCT_SCREENSAVER_HOME").is_none_or(|v| v.is_empty())) {
        // the user's profiles and playlists live in that OpenRCT2 folder too (a portable install's)
        std::env::set_var("RCT_SCREENSAVER_HOME", Path::new(dir).join("screensaver"));
    }
    let openrct2 = asked(parsed, "openrct2");
    if let Some(name) = asked(parsed, "live_build") {
        return Ok(live_build(&assets, name, &user_dir, false, out)?);
    }
    if let Some(name) = asked(parsed, "live_export") {
        let Some(to) = asked(parsed, "to") else { return Err(mistake(spec, "--live-export needs --to")) };
        return Ok(live_export(name, &abspath(to), &user_dir, out)?);
    }
    if let Some(bundle) = asked(parsed, "live_import") {
        return Ok(live_import(&assets, &abspath(bundle), &user_dir, out)?);
    }
    if let Some(name) = asked(parsed, "live_add") {
        let (park, list) = (asked(parsed, "park"), asked(parsed, "park_list"));
        if park.is_none() && list.is_none() {
            return Err(mistake(spec, "--live-add needs --park or --park-list"));
        }
        let picked = match (list, park) {
            (Some(list), _) => picked_parks(list, err),
            (None, Some(park)) => vec![abspath(park)],
            (None, None) => Vec::new(),
        };
        return Ok(live_add(&assets, name, &picked, &user_dir, openrct2, out)?);
    }
    if let Some(list) = asked(parsed, "live_new_parks") {
        let Some(to) = asked(parsed, "to") else { return Err(mistake(spec, "--live-new-parks needs --to")) };
        let picked = picked_parks(list, err);
        return Ok(live_new_parks(&assets, &picked, to, &user_dir, openrct2)?);
    }
    if let Some(list) = asked(parsed, "gallery_details") {
        return Ok(gallery_details(&assets, Path::new(list), &user_dir, out)?);
    }
    if let Some(folder) = asked(parsed, "live_new") {
        return Ok(live_new(&assets, &abspath(folder), &user_dir, openrct2)?);
    }
    if let Some(name) = asked(parsed, "live_copy") {
        let Some(to) = asked(parsed, "to") else { return Err(mistake(spec, "--live-copy needs --to")) };
        return Ok(live_copy(name, &abspath(to), &user_dir)?);
    }
    if let Some(result_json) = asked(parsed, "install_built") {
        check_installable(&user_dir, parsed.flag("force"))?;
        let result = built_from_result(&load_built(result_json).map_err(Error::from)?)?;
        for step in install(&result, &user_dir, &[], parsed.flag("camera_log"), false)? {
            writeln!(out, "installed {step}").map_err(Error::from)?;
        }
        return Ok(0);
    }
    let Some(playlist) = parsed.positionals().first() else {
        return Err(mistake(spec, "a playlist is needed (or --install-built)"));
    };
    build_and_install(parsed, playlist, &assets, &overrides, &user_dir, out).map(|()| 0).map_err(Stop::from)
}

fn picked_parks(list: &str, err: &mut dyn Write) -> Vec<String> {
    read_park_list(Path::new(list)).unwrap_or_else(|e| {
        let _ = writeln!(err, "park list: {e}");
        Vec::new()
    })
}

fn build_and_install(parsed: &Parsed, playlist: &str, assets: &Assets, overrides: &Table, user_dir: &Path, out: &mut dyn Write) -> Result<()> {
    let (mut pulled, mut props_found) = (Vec::new(), false);
    let install_wanted = parsed.flag("install");
    if install_wanted {
        check_installable(user_dir, parsed.flag("force"))?;
        let store = user_dir.join("plugin.store.json");
        pulled = pull_edits(playlist, &store)?;
        let stem = splitext(playlist).0;
        for (key, reset) in &pulled {
            if *reset {
                writeln!(out, "reset to playlist views, old views kept in {stem}.views.bak.json ({key})")?;
            } else {
                writeln!(out, "views from the editor -> {stem}.views.json ({key})")?;
            }
        }
        let (found, changed) = pull_props(playlist, &store)?;
        props_found = found;
        if !changed.is_empty() {
            writeln!(out, "playlist properties from the editor -> {playlist} ({}; the old file in {playlist}.bak)", changed.join(", "))?;
        }
        // the game's storage holds everything its live file does: the live file is baked now
        let name = playlist_name(playlist, None)?;
        if let Some(live) = livefile::for_playlist(Path::new(playlist), &name, Some(user_dir), true)? {
            livefile::mark_baked(&live, Some(user_dir), "install")?;
        }
    }
    let mut request = Request::new(playlist, parsed.text("out").unwrap_or("build/sequence"));
    request.seed = parsed.int("seed");
    request.layout = parsed.text("layout");
    request.use_edits = !parsed.flag("ignore_edits");
    request.overrides = Some(overrides);
    request.use_profiles = !parsed.flag("ignore_profiles");
    request.cache_dir = parsed.text("cache");
    request.use_live = !parsed.flag("ignore_live");
    request.user_dir = Some(user_dir);
    let result = build(assets, &request, None, out)?;
    report(&result, parsed.flag("route"), parsed.flag("animations"), out)?;
    if install_wanted {
        for step in install(&result, user_dir, &pulled, parsed.flag("camera_log"), props_found)? {
            writeln!(out, "installed {step}")?;
        }
    }
    Ok(())
}
