//! Labelling frames from the log alone: still or panning, park and view from the plugin's marks, park
//! switches from the load events, and which frames count.

use std::collections::HashMap;
use std::sync::OnceLock;

use indexmap::IndexMap;
use parkdata::pytext;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::log::{Frame, Log, Sample};

/// Frames this long after a mouse input mark are left out.
const INPUT_EXCLUDE_MS: f64 = 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    Still,
    Pan,
}

impl Motion {
    pub fn word(self) -> &'static str {
        match self {
            Motion::Still => "still",
            Motion::Pan => "pan",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Labels {
    pub park: Option<String>,
    pub view: Option<String>,
    pub overview: bool,
    pub motion: Motion,
    pub switch: bool,
    pub sim: f64,
    pub work: f64,
    pub keep: bool,
}

/// A frame with its labels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Labelled {
    #[serde(flatten)]
    pub frame: Frame,
    #[serde(flatten)]
    pub labels: Labels,
}

impl Labelled {
    /// Simulation time: the tick less the plugin's share.
    pub fn sim(&self) -> f64 {
        (self.frame.tick - self.frame.script).max(0.0)
    }

    /// Time spent on the frame, not time waited.
    pub fn work(&self) -> f64 {
        self.frame.tick + self.frame.input + self.frame.paint + self.frame.present
    }
}

fn values_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(\w+)=(\S+)").expect("a fixed pattern"))
}

/// The park named by a `park <n>/<m> <name>` mark's text.
fn park_of_mark(text: &str) -> String {
    let rest = &text[5..];
    rest.split_once(' ').map_or(rest, |(_, name)| name).to_owned()
}

/// The sorted `(time, text)` of the log's marks.
fn marks(log: &Log) -> Vec<(f64, &str)> {
    let mut marks: Vec<(f64, &str)> = log.events.iter().filter(|e| e.kind == "mark").map(|e| (e.t, e.text.as_str())).collect();
    marks.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    marks
}

/// Labels every frame; the interval of a frame that holds a memory sample's time is shortened by it.
pub fn label_frames(log: &Log, warmup_s: f64) -> Vec<Labelled> {
    let marks = marks(log);
    let mut loads: Vec<f64> = log.events.iter().filter(|e| e.kind == "load").map(|e| e.t).collect();
    loads.sort_by(f64::total_cmp);
    let mut samples: Vec<(f64, f64)> = log.samples.iter().map(|s| (s.t, s.sample_ms)).collect();
    samples.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let inputs: Vec<f64> = marks.iter().filter(|m| m.1.starts_with("input")).map(|m| m.0).collect();

    // Without view marks (the stock title player, plugin off) every frame after warm-up counts.
    let (mut park, mut view, mut overview): (Option<String>, Option<String>, bool) = (None, None, false);
    let mut seen_view = !marks.iter().any(|m| m.1.starts_with("view "));
    let (mut mi, mut li, mut si, mut ii) = (0, 0, 0, 0);
    let start = log.frames.first().map_or(0.0, |f| f.t);
    let mut out: Vec<Labelled> = Vec::with_capacity(log.frames.len());
    for raw in &log.frames {
        let mut f = raw.clone();
        let t = f.t;
        let begin = t - f.interval;
        while mi < marks.len() && marks[mi].0 <= t {
            let text = marks[mi].1;
            if text.starts_with("park ") {
                park = Some(park_of_mark(text));
            } else if let Some(rest) = text.strip_prefix("view ") {
                let (body, name) = rest.split_once(" | ").unwrap_or((rest, ""));
                let values: HashMap<&str, &str> = values_pattern()
                    .captures_iter(body)
                    .map(|c| (c.get(1).map_or("", |m| m.as_str()), c.get(2).map_or("", |m| m.as_str())))
                    .collect();
                view = Some(values.get("view").copied().unwrap_or("?").split('/').next().unwrap_or("").to_owned());
                overview = body.split(pytext::is_space).any(|w| w == "overview");
                if !pytext::strip(name).is_empty() {
                    park = Some(pytext::strip(name).to_owned());
                }
                seen_view = true;
            }
            mi += 1;
        }
        // A load event written during this frame: the frame holds the switch.
        let mut switch = false;
        while li < loads.len() && loads[li] <= t {
            if loads[li] > begin {
                switch = true;
            }
            li += 1;
        }
        // A sample written after the previous frame lands in this frame's interval: take it out.
        while si < samples.len() && samples[si].0 <= begin + 1e-6 {
            if let Some(prev) = out.last() {
                if samples[si].0 >= prev.frame.t - 1e-6 {
                    f.interval = (f.interval - samples[si].1).max(0.0);
                }
            }
            si += 1;
        }
        while ii < inputs.len() && inputs[ii] + INPUT_EXCLUDE_MS < t {
            ii += 1;
        }
        let recent_input = ii < inputs.len() && inputs[ii] <= t;
        let moved = out.last().is_some_and(|p| (f.vx, f.vy, f.zoom, f.rot) != (p.frame.vx, p.frame.vy, p.frame.zoom, p.frame.rot));
        let has_prev = !out.is_empty();
        let labelled = Labelled {
            labels: Labels {
                park: park.clone(),
                view: view.clone(),
                overview,
                motion: if moved { Motion::Pan } else { Motion::Still },
                switch,
                sim: (f.tick - f.script).max(0.0),
                work: f.tick + f.input + f.paint + f.present,
                keep: seen_view && t - start >= warmup_s * 1000.0 && !recent_input && has_prev,
            },
            frame: f,
        };
        out.push(labelled);
    }
    out
}

/// Mean simulation counts of one park.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimCounts {
    pub guests: i64,
    pub staff: i64,
    pub vehicles: i64,
    pub entities: i64,
    pub rides: i64,
}

/// Mean simulation counts per park, from the samples labelled by the latest park mark before each.
pub fn sim_size(log: &Log) -> IndexMap<String, SimCounts> {
    let marks = marks(log);
    // the park named by the latest park mark among the first n marks
    let mut park_after: Vec<Option<String>> = Vec::with_capacity(marks.len() + 1);
    park_after.push(None);
    for (_, text) in &marks {
        let latest = if text.starts_with("park ") { Some(park_of_mark(text)) } else { park_after.last().cloned().flatten() };
        park_after.push(latest);
    }
    let mut per: IndexMap<String, Vec<&Sample>> = IndexMap::new();
    for s in &log.samples {
        let n = marks.partition_point(|m| m.0 <= s.t);
        if let Some(park) = park_after[n].as_ref().filter(|p| !p.is_empty()) {
            per.entry(park.clone()).or_default().push(s);
        }
    }
    let mean = |ss: &[&Sample], pick: fn(&Sample) -> i64| -> i64 {
        let vals: Vec<f64> = ss.iter().map(|s| pick(s) as f64).collect();
        crate::stats::mean(&vals).round_ties_even() as i64
    };
    per.into_iter()
        .map(|(park, ss)| {
            let counts = SimCounts {
                guests: mean(&ss, |s| s.guests),
                staff: mean(&ss, |s| s.staff),
                vehicles: mean(&ss, |s| s.vehicles),
                entities: mean(&ss, |s| s.entities),
                rides: mean(&ss, |s| s.rides),
            };
            (park, counts)
        })
        .collect()
}
