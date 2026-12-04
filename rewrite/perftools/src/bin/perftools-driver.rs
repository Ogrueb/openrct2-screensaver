//! The check's call driver for the performance tools: tagged arguments in, tagged answers out.
#![forbid(unsafe_code)]

use std::path::Path;

use perftools::analysis::{self, Cells, CompareRow, LogAnalysis, Report};
use perftools::label::{self, Labelled};
use perftools::log::{self, Event, Log};
use perftools::markdown::{self, Cell};
use perftools::stats;
use rctcall::serde_json::{self, json, Map, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};

type Res<T> = Result<T, Failure>;

fn raised(what: impl std::fmt::Display) -> Failure {
    Failure::Raised(what.to_string())
}

/// Tagged JSON as plain JSON: tuples and sets as lists.
fn plain(v: &Value) -> Value {
    if tagged::is_tagged(v) {
        if let Some(items) = tagged::items(v) {
            return Value::Array(items.iter().map(plain).collect());
        }
        return v.clone();
    }
    match v {
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), plain(x))).collect()),
        other => other.clone(),
    }
}

fn text(v: &Value) -> Res<&str> {
    tagged::text(v).ok_or_else(|| raised(format!("not a string: {v}")))
}

fn number(v: &Value) -> Res<f64> {
    tagged::float(v).ok_or_else(|| raised(format!("not a number: {v}")))
}

fn numbers(v: &Value) -> Res<Vec<f64>> {
    tagged::items(v).ok_or_else(|| raised("not a list"))?.iter().map(number).collect()
}

fn typed<T: serde::de::DeserializeOwned>(v: &Value) -> Res<T> {
    serde_json::from_value(plain(v)).map_err(raised)
}

fn log_of(v: &Value) -> Res<Log> {
    let fields = tagged::object(v, "Log").ok_or_else(|| raised("not a Log"))?;
    let get = |k: &str| fields.get(k).ok_or_else(|| raised(format!("Log has no {k}")));
    let events = tagged::items(get("events")?)
        .ok_or_else(|| raised("events is not a list"))?
        .iter()
        .map(|e| {
            let parts = tagged::items(e).ok_or_else(|| raised("an event is a tuple"))?;
            match parts.as_slice() {
                [t, kind, text_] => Ok(Event { t: number(t)?, kind: text(kind)?.to_owned(), text: text(text_)?.to_owned() }),
                _ => Err(raised("an event has three items")),
            }
        })
        .collect::<Res<Vec<_>>>()?;
    Ok(Log {
        config: typed(get("config")?)?,
        frames: typed(get("frames")?)?,
        samples: typed(get("samples")?)?,
        events,
        bad_lines: typed(get("bad_lines")?)?,
    })
}

fn log_value(log: &Log, frames: Value) -> Value {
    let events: Vec<Value> = log.events.iter().map(|e| json!([e.t, e.kind, e.text])).collect();
    json!({"__obj__": "Log", "fields": {
        "config": log.config, "frames": frames, "samples": log.samples, "events": events, "bad_lines": log.bad_lines}})
}

fn to_value<T: serde::Serialize>(x: &T) -> Res<Value> {
    serde_json::to_value(x).map_err(raised)
}

fn cell_of(v: &Value) -> Cell {
    match v {
        Value::Null => Cell::Missing,
        Value::Bool(b) => Cell::Text(if *b { "True" } else { "False" }.into()),
        Value::Number(n) if n.is_f64() => Cell::Float(n.as_f64().unwrap_or(f64::NAN)),
        Value::Number(n) => Cell::Int(n.as_i64().unwrap_or(0)),
        Value::String(s) => Cell::Text(s.clone()),
        other => Cell::Text(other.to_string()),
    }
}

fn cells_of(v: &Value) -> Res<Cells> {
    let report = plain(v);
    typed(report.get("cells").ok_or_else(|| raised("no cells"))?)
}

fn table(v: &Value) -> Res<Map<String, Value>> {
    match plain(v) {
        Value::Object(m) => Ok(m),
        _ => Err(raised(format!("not a dict: {v}"))),
    }
}

fn rows_of(v: &Value) -> Res<Option<Vec<CompareRow>>> {
    if v.is_null() {
        Ok(None)
    } else {
        typed(v).map(Some)
    }
}

fn pairs_of(v: &Value) -> Res<Vec<(String, String)>> {
    plain(v)
        .as_array()
        .ok_or_else(|| raised("pairs is a list"))?
        .iter()
        .map(|p| {
            let items = p.as_array().ok_or_else(|| raised("a pair is a list"))?;
            let name = |i: usize| items.get(i).map(|n| n.as_str().unwrap_or("\u{0}").to_owned()).ok_or_else(|| raised("list index out of range"));
            Ok((name(0)?, name(1)?))
        })
        .collect()
}

fn handle(call: &Call) -> Res<Answer> {
    let arg = |name: &str| call.arg(name);
    let result = match call.func.as_str() {
        "perfreport.parse_log" => {
            let lines: Vec<&str> = tagged::items(arg("lines")?).ok_or_else(|| raised("lines is a list"))?.iter().map(text).collect::<Res<_>>()?;
            let log = log::parse_log(lines);
            log_value(&log, to_value(&log.frames)?)
        }
        "perfreport.read_log" => {
            let log = log::read_log(Path::new(text(arg("path")?)?))?;
            log_value(&log, to_value(&log.frames)?)
        }
        "perfreport.parse_load" => {
            let (park, stages) = log::parse_load(text(arg("text")?)?)?;
            json!([park, stages])
        }
        "perfreport.label_frames" => {
            let log = log_of(arg("log")?)?;
            let warmup = number(arg("warmup_s")?)?;
            let frames = label::label_frames(&log, warmup);
            let frames = to_value(&frames)?;
            return Ok(Answer {
                result: frames.clone(),
                args: Some(vec![log_value(&log, frames), arg("warmup_s")?.clone()]),
                stdout: String::new(),
            });
        }
        "perfreport.pct" => to_value(&stats::pct(&numbers(arg("values")?)?, number(arg("p")?)?))?,
        "perfreport.rnd" => {
            let x = arg("x")?;
            let n = number(arg("n")?)?;
            match x {
                Value::Null => Value::Null,
                Value::Number(k) if !k.is_f64() => x.clone(),
                _ => to_value(&stats::rnd(number(x)?, n.max(0.0) as usize))?,
            }
        }
        "perfreport.frame_stats" => {
            let frames: Vec<Labelled> = typed(arg("frames")?)?;
            let refs: Vec<&Labelled> = frames.iter().collect();
            to_value(&stats::frame_stats(&refs))?
        }
        "perfreport.worst_frames" => {
            let frames: Vec<Labelled> = typed(arg("frames")?)?;
            let refs: Vec<&Labelled> = frames.iter().collect();
            to_value(&stats::worst_frames(&refs, number(arg("n")?)?.max(0.0) as usize))?
        }
        "perfreport.linear_fit" => {
            let fit = stats::linear_fit(&numbers(arg("xs")?)?, &numbers(arg("ys")?)?);
            json!([fit.map(|f| f.0), fit.map(|f| f.1)])
        }
        "perfreport.correlation" => to_value(&stats::correlation(&numbers(arg("xs")?)?, &numbers(arg("ys")?)?))?,
        "perfreport.memory_stats" => to_value(&stats::memory_stats(&log_of(arg("log")?)?, number(arg("warmup_s")?)?)?)?,
        "perfreport.sim_size" => to_value(&label::sim_size(&log_of(arg("log")?)?))?,
        "perfreport.switches" => to_value(&analysis::switches(&log_of(arg("log")?)?)?)?,
        "perfreport.analyse_log" => {
            let log = log_of(arg("log")?)?;
            let warmup = number(arg("warmup_s")?)?;
            let result = to_value(&analysis::analyse_log(&log, warmup)?)?;
            // the Python labels the log's own frames in place
            let frames = to_value(&label::label_frames(&log, warmup))?;
            return Ok(Answer { result, args: Some(vec![log_value(&log, frames), arg("warmup_s")?.clone()]), stdout: String::new() });
        }
        "perfreport.find_cells" => {
            let found = analysis::find_cells(Path::new(text(arg("path")?)?))?;
            Value::Array(found.iter().map(|c| json!([c.cell, c.repeat, c.log.to_string_lossy(), c.meta])).collect())
        }
        "perfreport.summarise_cell" => {
            let results: Vec<LogAnalysis> = typed(arg("results")?)?;
            to_value(&analysis::summarise_cell(&results.iter().collect::<Vec<_>>()))?
        }
        "perfreport.analyse_run" => to_value(&analysis::analyse_run(Path::new(text(arg("path")?)?), number(arg("warmup_s")?)?)?)?,
        "perfreport.compare" => to_value(&analysis::compare(&cells_of(arg("a")?)?, &cells_of(arg("b")?)?, number(arg("threshold_pct")?)?))?,
        "perfreport.compare_pairs" => {
            let cells = cells_of(arg("report")?)?;
            to_value(&analysis::compare_pairs(&cells, &pairs_of(arg("pairs")?)?, number(arg("threshold_pct")?)?))?
        }
        "perfreport.fmt" => {
            let digits = number(arg("digits")?)?.max(0.0) as usize;
            Value::String(markdown::fmt(&cell_of(&plain(arg("v")?)), digits))
        }
        "perfreport.table" => {
            let header: Vec<&str> = tagged::items(arg("header")?).ok_or_else(|| raised("header is a list"))?.iter().map(text).collect::<Res<_>>()?;
            let rows: Vec<Vec<Cell>> = tagged::items(arg("rows")?)
                .ok_or_else(|| raised("rows is a list"))?
                .iter()
                .map(|r| Ok(tagged::items(r).ok_or_else(|| raised("a row is a list"))?.iter().map(|c| cell_of(&plain(c))).collect()))
                .collect::<Res<_>>()?;
            Value::String(markdown::table(&header, &rows))
        }
        "perfreport.markdown" => {
            let report: Report = typed(arg("report")?)?;
            let comparison = rows_of(arg("comparison")?)?;
            let pairs = rows_of(arg("pairs")?)?;
            Value::String(markdown::markdown(&report, comparison.as_deref(), pairs.as_deref()))
        }
        "perfrun.load_suite" => perftools::suite::load_suite(Path::new(text(arg("path")?)?))?.to_value(),
        "perfrun.merge_cell" => {
            let (base, cell) = (table(arg("base")?)?, table(arg("cell")?)?);
            perftools::suite::merge_cell(&base, &cell)?.to_value()
        }
        "perfrun.cell_order" => {
            let cells = tagged::items(arg("cells")?).ok_or_else(|| raised("cells is a list"))?;
            let repeats = tagged::float(arg("repeats")?).ok_or_else(|| raised("repeats is a number"))?;
            Value::Array(perftools::suite::cell_order(cells, repeats as i64).into_iter().map(|(c, r)| json!([c, r])).collect())
        }
        "perfrun.ini_value" => Value::String(perftools::ini::ini_value(&plain(arg("value")?))),
        "perfrun.patch_ini" => {
            let overrides: indexmap::IndexMap<String, Map<String, Value>> = typed(arg("overrides")?)?;
            Value::String(perftools::ini::patch_ini(text(arg("text")?)?, &overrides))
        }
        "perfrun.build_key" => {
            let cell = perftools::suite::merge_cell(&Map::new(), &table(arg("cell")?)?)?;
            let (playlist, key) = perftools::run::build_key(&cell, text(arg("suite_dir")?)?);
            json!([playlist, key])
        }
        "perfrun.park_size" => {
            let member = match arg("member")? {
                Value::Null => None,
                v => Some(text(v)?),
            };
            let catalogue = parkdata::nedesigns::Catalogue::shipped();
            to_value(&perftools::sample::park_size(&catalogue, text(arg("path")?)?, member)?)?
        }
        "perfrun.park_paths" => {
            let paths = perftools::sample::park_paths(text(arg("source")?)?)?;
            Value::Array(paths.into_iter().map(|(p, m)| json!([p, m])).collect())
        }
        "perfreport.load_report" => analysis::load_report(Path::new(text(arg("path")?)?))?.unwrap_or(Value::Null),
        _ => return Err(Failure::Unsupported),
    };
    Ok(Answer::of(result))
}

fn main() -> std::io::Result<()> {
    rctcall::serve("perftools", handle)
}
