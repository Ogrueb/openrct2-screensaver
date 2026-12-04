//! How stable a playlist's generated views are: each park's views rebuilt with every spot's score jittered by a
//! small random factor, counting the close-ups that move.

use std::io::Write;

use parkdata::pytext;
use routes::View;
use serde_json::{json, Value};

use crate::assets::Assets;
use crate::cli::{self, Arg, Nargs, Outcome, Type};
use crate::defaults::{merged_defaults, Layout, Table};
use crate::edits::Edits;
use crate::error::{Error, Result};
use crate::resolve::{resolve_park, Context};
use crate::settings::parse_playlist;
use crate::text::{percent_g, truthy};

/// How near, in tiles, a jittered close-up must be to count as the same.
const MATCH_TILES: i64 = 3;
/// How near, in world units of height.
const MATCH_HEIGHT: i64 = 48;

const DESCRIPTION: &str = "Measure how stable a playlist's generated views are: rebuild each park's views with every spot's score jittered by a small random factor (fixed seeds), standing in for a small change to the scoring, and count the close-ups that move.";

/// Whether two close-ups show the same thing: one zoom and angle, within a few tiles and a little height.
pub fn same(a: &View, b: &View) -> bool {
    a.zoom == b.zoom
        && a.rotation == b.rotation
        && (a.x - b.x).abs() <= MATCH_TILES as f64
        && (a.y - b.y).abs() <= MATCH_TILES as f64
        && (a.z - b.z).abs() <= MATCH_HEIGHT
}

/// The views of a park that are not overviews.
pub fn close_ups(views: &[View]) -> Vec<&View> {
    views.iter().filter(|v| !v.is_overview()).collect()
}

fn spec() -> cli::Spec {
    cli::Spec::new("viewstability.py", DESCRIPTION)
        .positional("playlist", Nargs::ZeroOrOne, "")
        .option(Arg::value(&["--runs"], "runs", "RUNS").typed(Type::Int).help("jittered builds per park (default 5)"))
        .option(Arg::value(&["--jitter"], "jitter", "JITTER").typed(Type::Float).help("largest score change, as a share (default 0.05)"))
        .option(Arg::append(&["--set"], "set", "OPTION=VALUE").help("override a [views] option"))
        .option(Arg::value(&["--park"], "park", "PARK").help("only parks whose file or name contains this text"))
}

/// The `viewstability` command line.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let spec = spec();
    let parsed = match spec.parse(args) {
        Outcome::Run(p) if p.positionals().is_empty() => match spec.error("the following arguments are required: playlist") {
            Outcome::Usage(text) => return cli::finish(err, &text, 2),
            _ => return 2,
        },
        Outcome::Run(p) => p,
        Outcome::Help(text) => return cli::finish(out, &text, 0),
        Outcome::Usage(text) => return cli::finish(err, &text, 2),
    };
    match measure(&parsed, out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}

fn mean(counts: &[usize]) -> Result<f64> {
    if counts.is_empty() {
        return Err(Error::value("mean requires at least one data point"));
    }
    // an exact integer sum over the count, rounded once, as statistics.mean does
    Ok(counts.iter().sum::<usize>() as f64 / counts.len() as f64)
}

fn measure(parsed: &cli::Parsed, out: &mut dyn Write) -> Result<()> {
    let playlist_path = parsed.positionals().first().cloned().unwrap_or_default();
    let runs = parsed.int("runs").unwrap_or(5);
    let jitter = parsed.float("jitter").unwrap_or(0.05);
    let playlist = parse_playlist(&parkdata::pytext::read_file(&playlist_path)?)?;
    let base_dir = std::path::Path::new(&pytext::abspath(&playlist_path)).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut overrides = Table::new();
    for item in parsed.list("set") {
        overrides.extend(parkdata::profiles::parse_toml(item)?);
    }
    let defaults = merged_defaults(playlist.get("views"), Some(&overrides));
    let assets = Assets::load()?;
    let (edits, library, profiles) = (Edits::new(), parkdata::companions::Library::new(), Table::new());
    let (mut total_moved, mut total) = (0.0f64, 0usize);
    writeln!(out, "{:<28} {:>7} {:>10} {:>9}", "park", "views", "moved/run", "min lead")?;
    let entries = match playlist.get("park") {
        Some(Value::Array(e)) => e.clone(),
        _ => Vec::new(),
    };
    for (i, entry) in entries.iter().enumerate() {
        let table = entry.as_object().ok_or_else(|| Error::value("a park entry is a table"))?;
        let file = table.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))?;
        let label = match table.get("name").filter(|n| truthy(n)).and_then(Value::as_str) {
            Some(n) => n.to_owned(),
            None => pytext::basename(file).to_owned(),
        };
        if let Some(wanted) = parsed.text("park") {
            if !format!("{label}{file}").to_lowercase().contains(&wanted.to_lowercase()) {
                continue;
            }
        }
        if table.get("view").is_some_and(truthy) {
            continue;
        }
        let resolve = |defaults: &Table, out: &mut dyn Write| -> Result<Vec<View>> {
            let cx = Context {
                assets: &assets,
                base_dir: &base_dir,
                defaults,
                layout: Layout::Plugin,
                edits: &edits,
                library: &library,
                park_profiles: &profiles,
                park_plugins: false,
            };
            Ok(resolve_park(table, i, &cx, out)?.views)
        };
        let base_views = resolve(&defaults, out)?;
        let base = close_ups(&base_views);
        let mut moved: Vec<usize> = Vec::new();
        for seed in 1..=runs {
            let mut jittered = defaults.clone();
            jittered.insert("jitter".into(), json!(jitter));
            jittered.insert("jitter_seed".into(), json!(seed));
            let views = resolve(&jittered, out)?;
            let run = close_ups(&views);
            moved.push(base.iter().filter(|v| !run.iter().any(|w| same(v, w))).count());
        }
        let leads: Vec<f64> = base
            .iter()
            .filter_map(|v| v.why.as_ref().and_then(|w| w.get("lead")).filter(|l| truthy(l)).and_then(Value::as_f64))
            .collect();
        let lead = leads.iter().copied().reduce(f64::min).map_or_else(|| "-".to_owned(), |m| format!("{m:.3}"));
        let average = mean(&moved)?;
        let shown: String = label.chars().take(28).collect();
        writeln!(out, "{:<28} {:>7} {:>10.1} {:>9}", shown, base.len(), average, lead)?;
        total_moved += average;
        total += base.len();
    }
    writeln!(
        out,
        "{:<28} {:>7} {:>10.1}   ({:.0}% of close-ups move under {}% jitter)",
        "all",
        total,
        total_moved,
        100.0 * total_moved / total.max(1) as f64,
        percent_g(100.0 * jitter)
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(x: f64, rotation: i64, overview: bool) -> View {
        let mut v = routes::placement::blank_view();
        (v.x, v.zoom, v.rotation) = (x, Some(0), Some(rotation));
        v.overview = overview.then_some(true);
        v
    }

    #[test]
    fn close_views_are_the_same() {
        assert!(same(&view(10.0, 1, false), &view(13.0, 1, false)));
        assert!(!same(&view(10.0, 1, false), &view(13.5, 1, false)));
        assert!(!same(&view(10.0, 1, false), &view(10.0, 2, false)));
    }

    #[test]
    fn overviews_are_not_close_ups() {
        let views = vec![view(0.0, 0, true), view(1.0, 0, false)];
        assert_eq!(close_ups(&views).len(), 1);
    }

    #[test]
    fn the_mean_needs_data() {
        assert!(mean(&[]).is_err());
        assert_eq!(mean(&[1, 2]).ok(), Some(1.5));
    }
}
