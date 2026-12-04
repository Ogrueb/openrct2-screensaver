//! The `renderviews` command line.

use std::io::Write;

use pipeline::cli::{self, Arg, Nargs, Outcome, Spec};

use crate::sheet::{run as render_sheet, Request};

const DESCRIPTION: &str = "Render every view of a built playlist to PNG with OpenRCT2's headless screenshot command, plus an index.html contact sheet (and renders.json, the files per park key, for the settings page), so views can be judged (and compared between builds) without playing the screensaver.";

fn spec() -> Spec {
    Spec::new("renderviews.py", DESCRIPTION)
        .positional("playlist", Nargs::ZeroOrOne, "the .playlist.json written by mksequence.py")
        .option(Arg::value(&["--openrct2"], "openrct2", "OPENRCT2").help("OpenRCT2 executable (on Windows openrct2.com or openrct2.exe)"))
        .option(Arg::value(&["-o", "--out"], "out", "OUT").default("build/renders").help("output directory (default: build/renders)"))
        .option(Arg::value(&["--park"], "park", "PARK").help("only parks whose name or file contains this text"))
        .option(Arg::flag(&["--angles"], "angles").help("also render each overview from all four angles"))
        .option(Arg::value(&["--size"], "size", "SIZE").default("1920x1080").help("screen size the views are judged at"))
        .option(Arg::value(&["--reuse"], "reuse", "REUSE").help("an earlier render set (folder): pictures it already has are copied, not rendered again"))
}

/// `WIDTHxHEIGHT` as `--size` takes it.
fn parse_size(text: &str) -> Option<[i64; 2]> {
    let lower = text.to_lowercase();
    let mut parts = lower.split('x').map(|p| parkdata::pyval::to_int(&serde_json::Value::String(p.to_owned())).ok());
    let (w, h) = (parts.next()??, parts.next()??);
    parts.next().is_none().then_some([w, h])
}

/// Runs the tool; the status is 1 when a render failed.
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
    let Some(size) = parse_size(parsed.text("size").unwrap_or("1920x1080")) else {
        let _ = writeln!(err, "error: --size takes WIDTHxHEIGHT");
        return 1;
    };
    let request = Request {
        playlist: &parsed.positionals()[0],
        openrct2: parsed.text("openrct2").unwrap_or_default(),
        out: parsed.text("out").unwrap_or("build/renders"),
        park: parsed.text("park"),
        angles: parsed.flag("angles"),
        size,
        reuse: parsed.text("reuse"),
    };
    match render_sheet(&request, out) {
        Ok(status) => status,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}
