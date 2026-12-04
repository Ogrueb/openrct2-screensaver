//! Reading the engine's perf log: one line per record, `F` frames, `M` memory samples, `E` events and
//! `C` configuration.

use std::path::Path;
use std::sync::OnceLock;

use indexmap::IndexMap;
use parkdata::pytext;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub t: f64,
    pub interval: f64,
    pub ticks: f64,
    pub tick: f64,
    pub script: f64,
    pub input: f64,
    pub paint: f64,
    pub present: f64,
    pub vx: i64,
    pub vy: i64,
    pub zoom: i64,
    pub rot: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub t: f64,
    pub sample_ms: f64,
    pub private: i64,
    pub working: i64,
    pub handles: i64,
    pub gdi: i64,
    pub js_malloc: i64,
    pub js_used: i64,
    pub img_used: i64,
    pub img_free_runs: i64,
    pub img_largest: i64,
    pub guests: i64,
    pub staff: i64,
    pub vehicles: i64,
    pub litter: i64,
    pub entities: i64,
    pub rides: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub t: f64,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Log {
    pub config: IndexMap<String, String>,
    pub frames: Vec<Frame>,
    pub samples: Vec<Sample>,
    pub events: Vec<Event>,
    pub bad_lines: usize,
}

/// `float(text)`.
pub fn py_float(text: &str) -> Option<f64> {
    parkdata::pyval::parse_float_text(text)
}

/// `int(text)`: spaces around, a sign, digits with single underscores between them.
pub fn py_int(text: &str) -> Option<i64> {
    let t = pytext::strip(text);
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    let valid = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_');
    if valid {
        t.replace('_', "").parse().ok()
    } else {
        None
    }
}

fn floats(parts: &[&str]) -> Option<Vec<f64>> {
    parts.iter().map(|p| py_float(p)).collect()
}

fn ints(parts: &[&str]) -> Option<Vec<i64>> {
    parts.iter().map(|p| py_int(p)).collect()
}

fn frame_of(line: &str) -> Option<Frame> {
    let parts: Vec<&str> = line.split(',').collect();
    if parts.len() != 13 {
        return None;
    }
    let f = floats(&parts[1..9])?;
    let i = ints(&parts[9..13])?;
    Some(Frame {
        t: f[0],
        interval: f[1],
        ticks: f[2],
        tick: f[3],
        script: f[4],
        input: f[5],
        paint: f[6],
        present: f[7],
        vx: i[0],
        vy: i[1],
        zoom: i[2],
        rot: i[3],
    })
}

fn sample_of(line: &str) -> Option<Sample> {
    let parts: Vec<&str> = line.split(',').collect();
    if parts.len() != 18 {
        return None;
    }
    let t = py_float(parts[1])?;
    let sample_ms = py_float(parts[2])?;
    let i = ints(&parts[3..18])?;
    Some(Sample {
        t,
        sample_ms,
        private: i[0],
        working: i[1],
        handles: i[2],
        gdi: i[3],
        js_malloc: i[4],
        js_used: i[5],
        img_used: i[6],
        img_free_runs: i[7],
        img_largest: i[8],
        guests: i[9],
        staff: i[10],
        vehicles: i[11],
        litter: i[12],
        entities: i[13],
        rides: i[14],
    })
}

/// A log from its lines (with or without their line ends); a line that does not read counts as bad.
pub fn parse_log<'a>(lines: impl IntoIterator<Item = &'a str>) -> Log {
    let mut log = Log::default();
    for line in lines {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let ok = match line.as_bytes()[0] {
            b'F' => frame_of(line).map(|f| log.frames.push(f)).is_some(),
            b'M' => sample_of(line).map(|s| log.samples.push(s)).is_some(),
            b'E' => {
                let mut parts = line.splitn(4, ',');
                match (parts.next(), parts.next(), parts.next(), parts.next()) {
                    (Some(_), Some(t), Some(kind), Some(text)) => py_float(t)
                        .map(|t| log.events.push(Event { t, kind: kind.to_owned(), text: text.to_owned() }))
                        .is_some(),
                    _ => false,
                }
            }
            b'C' => {
                let mut parts = line.splitn(3, ',');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some(_), Some(_), Some(text)) => {
                        for pair in text.split(pytext::is_space).filter(|w| !w.is_empty()) {
                            if let Some((k, v)) = pair.split_once('=') {
                                log.config.insert(k.to_owned(), v.to_owned());
                            }
                        }
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if !ok {
            log.bad_lines += 1; // a line cut short by a crash or a forced stop
        }
    }
    log
}

/// Reads a perf log file; bytes that are not UTF-8 become U+FFFD and lone `\r` ends a line, as Python's
/// text mode reads it.
pub fn read_log(path: &Path) -> Result<Log> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").replace('\r', "\n");
    Ok(parse_log(text.split_inclusive('\n')))
}

fn stage_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\s(\w+)=([\d.]+)ms").expect("a fixed pattern"))
}

/// A load event's text, `<park> read=..ms objects=..ms ... total=..ms`, as the park and its stage times.
pub fn parse_load(text: &str) -> Result<(String, IndexMap<String, f64>)> {
    let padded = format!(" {text}");
    let park = match stage_pattern().find(&padded) {
        // a match at the very start makes Python's `text[:start - 1]` drop the last character
        Some(m) if m.start() == 0 => pytext::strip(text.char_indices().last().map_or("", |(i, _)| &text[..i])).to_owned(),
        Some(m) => pytext::strip(&text[..m.start() - 1]).to_owned(),
        None => pytext::strip(text).to_owned(),
    };
    let mut stages = IndexMap::new();
    for caps in stage_pattern().captures_iter(&padded) {
        let ms = py_float(&caps[2]).ok_or_else(|| Error::value(format!("could not convert string to float: '{}'", &caps[2])))?;
        stages.insert(caps[1].to_owned(), ms);
    }
    Ok((park, stages))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_bad_lines() {
        let log = parse_log(["# x", "C,0,a=1 b=2", "E,1.0,mark,park 1/2 Tin", "F,25.0,25", "Z", "E,x,mark,t"]);
        assert_eq!(log.config.len(), 2);
        assert_eq!(log.events.len(), 1);
        assert_eq!(log.bad_lines, 3);
    }

    #[test]
    fn load_text() {
        let (park, stages) = parse_load("Big Park read=10.0ms total=20.0ms").unwrap();
        assert_eq!(park, "Big Park");
        assert_eq!(stages["total"], 20.0);
        assert!(parse_load("A read=..ms").is_err());
        assert_eq!(parse_load("a=1ms").unwrap().0, "a=1m");
    }
}
