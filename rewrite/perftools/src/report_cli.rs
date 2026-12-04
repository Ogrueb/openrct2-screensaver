//! The `perfreport` command line.

use std::io::Write;
use std::path::Path;

use parkdata::pyjson;
use parkdata::pytext;
use pipeline::cli::{self, Arg, Nargs, Outcome, Spec, Type};
use serde_json::Value;

use crate::analysis::{analyse_run, compare, compare_pairs, load_report, Comparison, Report};
use crate::error::{Error, Result};
use crate::markdown::markdown;

const DESCRIPTION: &str = "Numbers from engine perf logs (`openrct2 --perf-log`, engine patch 0021), for performance tests.";

pub fn spec() -> Spec {
    Spec::new("perfreport.py", DESCRIPTION)
        .positional("path", Nargs::OneOrMore, "run folder (tools/perfrun.py) or one perf log")
        .option(Arg::value(&["--compare"], "compare", "COMPARE").help("earlier run folder or report.json (baseline)"))
        .option(Arg::value(&["--pairs"], "pairs", "PAIRS").help("JSON list of [cell A, cell B] pairs to compare inside the run"))
        .option(Arg::value(&["--warmup"], "warmup", "WARMUP").typed(Type::Float).default("30.0").help("seconds left out at the start of each log"))
        .option(Arg::value(&["--threshold"], "threshold", "THRESHOLD").typed(Type::Float).default("5.0").help("smallest change in % reported as a difference"))
        .option(Arg::value(&["--out"], "out", "OUT").help("folder for report.md and report.json (default: the run folder)"))
        .option(Arg::flag(&["--quiet"], "quiet"))
}

/// Cell names of an A/B pair as Python indexes them: a list's first two items, or a text's first two letters.
fn pair_of(pair: &Value) -> Result<(String, String)> {
    let name = |v: Option<&Value>| match v {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Ok("\u{0}".to_owned()), // not a text: no cell has this name
        None => Err(Error::value("list index out of range")),
    };
    match pair {
        Value::Array(items) => Ok((name(items.first())?, name(items.get(1))?)),
        Value::String(s) => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(a), Some(b)) => Ok((a.to_string(), b.to_string())),
                _ => Err(Error::value("string index out of range")),
            }
        }
        _ => Err(Error::value("a pair is a list")),
    }
}

/// Reads a report kept as a baseline, else analyses the folder.
fn baseline(path: &str, warmup: f64) -> Result<Report> {
    match load_report(Path::new(path))?.filter(parkdata::pyval::truthy) {
        Some(v) => Ok(serde_json::from_value(v)?),
        None => analyse_run(Path::new(path), warmup),
    }
}

/// Runs the command line; the status is 1 when a comparison finds a number worse.
pub fn main(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<i32> {
    let spec = spec();
    let parsed = match spec.parse(args) {
        Outcome::Run(p) => p,
        Outcome::Help(text) => return Ok(cli::finish(out, &text, 0)),
        Outcome::Usage(text) => return Ok(cli::finish(err, &text, 2)),
    };
    let [path] = parsed.positionals() else {
        let extra = parsed.positionals().get(1..).unwrap_or_default().join(" ");
        if let Outcome::Usage(text) = spec.error(&format!("unrecognized arguments: {extra}")) {
            return Ok(cli::finish(err, &text, 2));
        }
        return Ok(2);
    };
    let warmup = parsed.float("warmup").unwrap_or(30.0);
    let threshold = parsed.float("threshold").unwrap_or(5.0);

    let mut report = analyse_run(Path::new(path), warmup)?;
    let mut comparison = None;
    if let Some(with) = parsed.text("compare") {
        let base = baseline(with, warmup)?;
        let rows = compare(&base.cells, &report.cells, threshold);
        report.comparison = Some(Comparison { with: pytext::abspath(with), rows: rows.clone() });
        comparison = Some(rows);
    }
    let mut pairs = None;
    if let Some(text) = parsed.text("pairs") {
        let wanted: Value = serde_json::from_str(text)?;
        let list = wanted.as_array().ok_or_else(|| Error::value("--pairs is a JSON list"))?;
        let names = list.iter().map(pair_of).collect::<Result<Vec<_>>>()?;
        let rows = compare_pairs(&report.cells, &names, threshold);
        report.pairs = Some(rows.clone());
        pairs = Some(rows);
    }
    let out_dir = match parsed.text("out") {
        Some(dir) => dir.to_owned(),
        None if Path::new(path).is_dir() => path.clone(),
        None => {
            let full = pytext::abspath(path);
            Path::new(&full).parent().map_or(String::new(), |p| pytext::path_text(p))
        }
    };
    let md = markdown(&report, comparison.as_deref(), pairs.as_deref());
    let json = pyjson::dumps_indent(&serde_json::to_value(&report)?, 1);
    std::fs::write(Path::new(&out_dir).join("report.json"), json)?;
    std::fs::write(Path::new(&out_dir).join("report.md"), &md)?;
    if !parsed.flag("quiet") {
        let _ = writeln!(out, "{md}");
        let _ = writeln!(out, "wrote {}", Path::new(&out_dir).join("report.md").display());
    }
    let worse = comparison.is_some_and(|rows| rows.iter().any(|r| r.verdict == "worse"));
    Ok(i32::from(worse))
}
