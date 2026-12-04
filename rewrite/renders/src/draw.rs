//! The `drawviews` command line: builds a playlist, renders each park from every angle and serves the drawing page.

use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pipeline::assets::Assets;
use pipeline::build::{build, Request};
use pipeline::cli::{self, Arg, Nargs, Outcome, Spec, Type};
use pipeline::defaults::merged_defaults;
use pipeline::edits::edits_path;
use pipeline::park::Park;
use serde_json::Value;

use crate::plan::{park_box, ContentBox};
use crate::renders::Renders;
use crate::screen::default_screen;
use crate::server::{serve, Shared};
use crate::state::{page_state, DrawPark};
use crate::store::Store;
use crate::{Error, Result};

const DESCRIPTION: &str = "Draw a playlist's views by hand in the browser, on renders of each park from all four angles.";

fn spec() -> Spec {
    let user_dir = parkdata::userdata::openrct2_dir().to_string_lossy().into_owned();
    Spec::new("drawviews.py", DESCRIPTION)
        .positional("playlist", Nargs::ZeroOrOne, "the playlist (.toml); views are saved next to it in <playlist>.views.json")
        .option(Arg::value(&["--openrct2"], "openrct2", "OPENRCT2").help("OpenRCT2 executable (on Windows openrct2.com or openrct2.exe)"))
        .option(Arg::value(&["--screen"], "screen", "SCREEN").help("screen size views are drawn for, as WIDTHxHEIGHT in game pixels (default: from OpenRCT2's config.ini, else 1920x1080)"))
        .option(Arg::value(&["--user-dir"], "user_dir", "USER_DIR").help(Box::leak(format!("OpenRCT2 user directory, for config.ini (default: {user_dir})").into_boxed_str())))
        .option(Arg::value(&["-o", "--out"], "out", "OUT").default("build/drawviews").help("build and render directory (default: build/drawviews)"))
        .option(Arg::value(&["--port"], "port", "PORT").typed(Type::Int))
        .option(Arg::flag(&["--no-browser"], "no_browser").help("don't open the page in a browser"))
}

/// `WIDTHxHEIGHT` as `--screen` takes it.
fn parse_screen(text: &str) -> Result<(i64, i64)> {
    let bad = || Error::value("--screen takes WIDTHxHEIGHT, e.g. 1920x1080");
    let text = parkdata::pytext::strip(text);
    let (w, h) = text.split_once(['x', 'X']).ok_or_else(bad)?;
    let digits = |s: &str| -> Result<i64> {
        let s = s.trim();
        if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
            return Err(bad());
        }
        s.parse().map_err(|_| bad())
    };
    Ok((digits(w)?, digits(h)?))
}

fn draw_park(park: &Park, dir: &str) -> Result<DrawPark> {
    let content_box = match park.content_box.as_ref().filter(|b| parkdata::pyval::truthy(b)) {
        Some(b) => serde_json::from_value::<ContentBox>(b.clone())?,
        None => park_box(&Path::new(dir).join(&park.file_name)),
    };
    Ok(DrawPark {
        key: park.key.clone(),
        name: park.name.clone(),
        file_name: park.file_name.clone(),
        content_box: Some(content_box),
        views: park.views.clone(),
        default_views: park.default_views.clone(),
        view_screen: pair(park.view_screen.as_ref()),
        data: park.data.clone(),
    })
}

/// A two-number list as a screen size.
pub fn pair(v: Option<&Value>) -> Option<[f64; 2]> {
    let items = v?.as_array()?;
    Some([items.first()?.as_f64()?, items.get(1)?.as_f64()?])
}

fn start(parsed: &cli::Parsed, out: &mut dyn Write) -> Result<(TcpListener, Arc<Shared>)> {
    let playlist = parsed.positionals().first().ok_or_else(|| Error::value("a playlist is needed"))?.as_str();
    let openrct2 = parsed.text("openrct2").ok_or_else(|| Error::value("--openrct2 is needed"))?;
    let (screen, source) = match parsed.text("screen") {
        Some(text) => (parse_screen(text)?, "--screen".to_owned()),
        None => {
            let dir = parsed.text("user_dir").map_or_else(parkdata::userdata::openrct2_dir, PathBuf::from);
            match default_screen(&dir) {
                (Some(screen), source) => (screen, source),
                (None, reason) => ((1920, 1080), format!("default ({reason})")),
            }
        }
    };
    writeln!(out, "screen {}x{} ({})", screen.0, screen.1, source)?;
    writeln!(out, "building {playlist} ...")?;
    let out_dir = parsed.text("out").unwrap_or("build/drawviews");
    let sequence = Path::new(out_dir).join("sequence").to_string_lossy().into_owned();
    let assets = Assets::load()?;
    let built = build(&assets, &Request::new(playlist, &sequence), None, out)?;
    let parks: Vec<DrawPark> = built.parks.iter().map(|p| draw_park(p, &built.dir)).collect::<Result<_>>()?;
    let store = Store::new(PathBuf::from(edits_path(playlist)), Some(screen));
    let playlist_table = pipeline::settings::parse_playlist(&parkdata::pytext::read_file(playlist)?)?;
    let options = merged_defaults(playlist_table.get("views"), None);
    let mut timing = serde_json::Map::new();
    for key in ["park_time", "base_views", "view_time", "overview_lead"] {
        let value = options.get(key).ok_or_else(|| Error::value(format!("'{key}'")))?;
        timing.insert(key.to_owned(), parkdata::pyval::float_value(crate::text::float_of(value)?));
    }
    let design = pair(built.playlist.as_ref().and_then(|p| p.get("screen")));
    let state = page_state(&built.name, &parks, design, screen, &source, store.path(), Value::Object(timing))?;
    let renders = Arc::new(Renders::new(openrct2, parks, Path::new(&built.dir), &Path::new(out_dir).join("renders"))?);
    renders.warm();
    let page = parkdata::root::project_root().map(|r| r.join("tools").join("drawviews.html")).unwrap_or_else(|| PathBuf::from("tools/drawviews.html"));
    let port = parsed.int("port").unwrap_or(8765);
    let port = u16::try_from(port).map_err(|_| Error::value("bind(): port must be 0-65535."))?;
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    Ok((listener, Arc::new(Shared { state: Mutex::new(state), renders, store, page })))
}

/// Runs the tool; it serves until interrupted.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let spec = spec();
    let parsed = match spec.parse(args) {
        Outcome::Run(p) => p,
        Outcome::Help(text) => return cli::finish(out, &text, 0),
        Outcome::Usage(text) => return cli::finish(err, &text, 2),
    };
    if parsed.positionals().is_empty() || parsed.text("openrct2").is_none() {
        let missing = if parsed.positionals().is_empty() { "playlist, --openrct2" } else { "--openrct2" };
        return match spec.error(&format!("the following arguments are required: {missing}")) {
            Outcome::Usage(text) => cli::finish(err, &text, 2),
            _ => 2,
        };
    }
    let (listener, shared) = match start(&parsed, out) {
        Ok(started) => started,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            return 1;
        }
    };
    let port = listener.local_addr().map_or(0, |a| a.port());
    let url = format!("http://127.0.0.1:{port}/");
    let _ = writeln!(out, "views are saved to {}", shared.store.path().display());
    let _ = writeln!(out, "open {url} (Ctrl+C to stop)");
    let _ = out.flush();
    if !parsed.flag("no_browser") {
        open_browser(&url);
    }
    let renders = Arc::clone(&shared.renders);
    let _ = ctrlc::set_handler(move || {
        renders.stop();
        std::process::exit(0)
    });
    serve(&listener, &shared);
    0
}

/// Opens the page in the default browser, as far as the system has one.
fn open_browser(url: &str) {
    if cfg!(windows) {
        // os.startfile's default action for a URL, without cmd (which would split the URL at "&")
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
        return;
    }
    for opener in ["xdg-open", "open"] {
        if std::process::Command::new(opener).arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok() {
            return;
        }
    }
}
