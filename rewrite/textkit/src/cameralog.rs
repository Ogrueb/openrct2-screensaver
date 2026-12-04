//! Per-view camera timings from an OpenRCT2 log written with the plugin's camera log on.

use crate::pytext::{json_string, parse_int, split, strip, universal_lines};
use crate::Error;
use indexmap::IndexMap;
use regex::Regex;
use std::io::Write;
use std::sync::OnceLock;

/// One plugin update of timing jitter (ms).
const SLACK: i64 = 60;

/// `key=value` pairs of a log line, in order.
pub type Values = IndexMap<String, String>;

/// One view and the events that happened while it was on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub t: i64,
    pub park: i64,
    pub view: String,
    pub panned: bool,
    pub overview: bool,
    pub hold: i64,
    pub changes: Vec<(i64, String)>,
    pub plan: Option<Values>,
    pub move_at: Option<i64>,
    pub stop: Option<i64>,
    pub held: bool,
    pub name: String,
    pub peak: Option<i64>,
    pub ticks: Option<i64>,
    /// Set by [`analyse`]: how long the camera rested at its spot before a change on arrival.
    pub rest: Option<i64>,
}

/// One printed line of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub park: String,
    pub view: String,
    pub arrive: &'static str,
    pub total: Option<i64>,
    pub after_change: Option<i64>,
    pub still: Option<i64>,
    pub moving: Option<i64>,
    pub speed: Option<i64>,
    pub travel: String,
    pub zoom: String,
    pub tol: Option<i64>,
    pub peak: Option<i64>,
    pub ticks: Option<i64>,
    pub tick_share: Option<f64>,
    pub rest: Option<i64>,
    pub problems: Vec<String>,
}

/// The limits `analyse` flags against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub change_hold: f64,
    pub arrive_hold: f64,
    pub tolerance: f64,
    pub tolerance_step: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { change_hold: 2.0, arrive_hold: 1.0, tolerance: 500.0, tolerance_step: 100.0 }
    }
}

/// Visits of one animation, each the park ticks of its arrivals.
pub type Visits = Vec<Vec<i64>>;

struct Patterns {
    line: Regex,
    park: Regex,
    held: Regex,
    ansi: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        line: Regex::new(r"\[RCT Screensaver\] camera ([0-9]+) (\w+) ?(.*)$").expect("fixed pattern"),
        park: Regex::new(r"\[RCT Screensaver\] park ([0-9]+)/[0-9]+: (.*)$").expect("fixed pattern"),
        held: Regex::new(r"\[RCT Screensaver\] (holding|released) view").expect("fixed pattern"),
        ansi: Regex::new("\u{1b}\\[[0-9;]*m").expect("fixed pattern"),
    })
}

fn int(text: &str) -> Result<i64, Error> {
    parse_int(text).ok_or_else(|| Error::Input(format!("invalid literal for int(): {text:?}")))
}

/// The `key=value` words of `text`.
pub fn values(text: &str) -> Values {
    let mut out = Values::new();
    for word in split(text) {
        if let Some((k, v)) = word.split_once('=') {
            out.insert(k.to_string(), v.to_string());
        }
    }
    out
}

fn clean(line: &str) -> String {
    let no_colour = patterns().ansi.replace_all(line, "");
    strip(&no_colour).trim_matches('\'').to_string()
}

fn lines_of(path: &str) -> Result<Vec<String>, Error> {
    let bytes = std::fs::read(path).map_err(|e| Error::Input(format!("{path}: {e}")))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(universal_lines(&text).into_iter().map(clean).collect())
}

fn partition<'a>(s: &'a str, sep: &str) -> (&'a str, &'a str) {
    s.split_once(sep).unwrap_or((s, ""))
}

/// The views in play order. Prints a note when the view was held during the run.
pub fn read(path: &str, out: &mut dyn Write) -> Result<Vec<View>, Error> {
    let p = patterns();
    let mut views: Vec<View> = Vec::new();
    let mut parks: IndexMap<i64, String> = IndexMap::new();
    let mut held = false;
    for line in lines_of(path)? {
        if let Some(m) = p.park.captures(&line) {
            parks.insert(int(&m[1])?, strip(&m[2]).to_string());
            continue;
        }
        if p.held.is_match(&line) {
            held = true;
            if let Some(v) = views.last_mut() {
                v.held = true;
            }
            continue;
        }
        let Some(m) = p.line.captures(&line) else { continue };
        let t = int(&m[1])?;
        let (event, rest) = (&m[2], &m[3]);
        if event == "view" {
            let (rest, name) = partition(rest, " | ");
            let v = values(rest);
            let words: Vec<&str> = split(rest).collect();
            let park = match v.get("park") {
                Some(s) => int(s)?,
                None => 0,
            };
            let name = match strip(name) {
                "" => parks.get(&park).cloned().unwrap_or_default(),
                n => n.to_string(),
            };
            views.push(View {
                t,
                park,
                view: v.get("view").cloned().unwrap_or_else(|| "?".to_string()),
                panned: words.contains(&"panned"),
                overview: words.contains(&"overview"),
                hold: match v.get("hold") {
                    Some(s) => int(s)?,
                    None => 0,
                },
                changes: Vec::new(),
                plan: None,
                move_at: None,
                stop: None,
                held: false,
                name,
                peak: None,
                ticks: None,
                rest: None,
            });
            continue;
        }
        let Some(cur) = views.last_mut() else { continue };
        match event {
            "plan" => cur.plan = if strip(rest) == "cut" { None } else { Some(values(rest)) },
            "change" => cur.changes.push((t, strip(rest).to_string())),
            "move" => cur.move_at = Some(t),
            "stop" => {
                cur.stop = Some(t);
                let stop = values(rest);
                if let Some(s) = stop.get("peak") {
                    cur.peak = Some(int(s)?);
                }
                if let Some(s) = stop.get("ticks") {
                    cur.ticks = Some(int(s)?);
                }
            }
            _ => {}
        }
    }
    if held {
        writeln!(out, "note: the view was held (Space) during the run; held views are marked and not flagged")
            .map_err(|e| Error::Input(e.to_string()))?;
    }
    Ok(views)
}

/// The table rows, and those among them that have problems. Moves arrival changes to the next view.
pub fn analyse(views: &mut [View], settings: &Settings) -> Result<(Vec<Row>, Vec<Row>), Error> {
    // A change on arrival is logged as the pan ends, before the next view starts.
    for i in 0..views.len() {
        views[i].rest = None;
        let Some(stop) = views[i].stop else { continue };
        let arrival: Vec<(i64, String)> = views[i].changes.iter().filter(|c| c.0 >= stop).cloned().collect();
        if let Some(first) = arrival.first() {
            views[i].rest = Some(first.0 - stop);
            views[i].changes.retain(|c| c.0 < stop);
            if let Some(next) = views.get_mut(i + 1) {
                let mut merged = arrival;
                merged.append(&mut next.changes);
                next.changes = merged;
            }
        }
    }
    let mut rows = Vec::new();
    let mut flags = Vec::new();
    for (i, v) in views.iter().enumerate() {
        let next = views.get(i + 1);
        let end = next.map(|n| n.t);
        let total = end.map(|e| e - v.t);
        let mut stills = Vec::new();
        for (t, _) in &v.changes {
            match (v.move_at, end) {
                (Some(m), _) if m >= *t => stills.push(m - t),
                (None, Some(e)) => stills.push(e - t),
                _ => {}
            }
        }
        let plan = v.plan.clone().unwrap_or_default();
        let travel = plan.get("travel").cloned().unwrap_or_default();
        let zoom = match plan.get("out") {
            Some(o) if !o.is_empty() => o.clone(),
            _ => partition_after(&travel, 'z'),
        };
        let moving = match (v.move_at, v.stop) {
            (Some(m), Some(s)) => Some(s - m),
            _ => None,
        };
        let mut row = Row {
            park: if v.name.is_empty() { format!("park {}", v.park) } else { v.name.clone() },
            view: v.view.clone(),
            arrive: if v.panned { "pan" } else { "cut" },
            total,
            after_change: stills.iter().copied().min(),
            still: match v.move_at {
                Some(m) => Some(m - v.t),
                None => total,
            },
            moving,
            speed: match plan.get("speed") {
                Some(s) => Some(int(s)?),
                None => None,
            },
            travel,
            zoom,
            tol: match plan.get("tol") {
                Some(s) => Some(int(s)?),
                None => None,
            },
            peak: v.peak,
            ticks: v.ticks,
            tick_share: None,
            rest: v.rest,
            problems: Vec::new(),
        };
        row.tick_share = match (v.ticks, moving) {
            (Some(t), Some(m)) if t != 0 && m != 0 => Some(t as f64 / (m as f64 / 25.0)),
            _ => None,
        };
        if !v.held {
            // Only stills that end in a pan count; zip pairs changes with stills by position.
            let moved: Vec<i64> = v
                .changes
                .iter()
                .zip(&stills)
                .filter(|((t, _), _)| v.move_at.is_some_and(|m| m >= *t) && (v.panned || t - v.t > SLACK))
                .map(|(_, s)| *s)
                .collect();
            if let Some(&least) = moved.iter().min() {
                if (least as f64) < settings.change_hold * 1000.0 - SLACK as f64 {
                    row.problems.push(format!("still {:.1} s after a change", least as f64 / 1000.0));
                }
            }
            if let Some(rest) = row.rest {
                if (rest as f64) < settings.arrive_hold * 1000.0 - SLACK as f64 {
                    row.problems.push(format!("rest {:.1} s before a change", rest as f64 / 1000.0));
                }
            }
            if v.move_at.is_some() && v.stop.is_none() && next.is_some() {
                row.problems.push("pan cut short".to_string());
            }
            if let (Some(speed), false, false) = (row.speed, row.zoom.is_empty(), v.overview) {
                let tolerance = match row.tol {
                    Some(t) if t != 0 => t as f64,
                    _ => {
                        let z = int(&row.zoom)?;
                        settings.tolerance_step.max(settings.tolerance - settings.tolerance_step * (z + 2) as f64)
                    }
                };
                if speed as f64 > tolerance * 1.05 {
                    row.problems.push(format!("{speed} px/s over {}", tolerance as i64));
                }
            }
        }
        if !row.problems.is_empty() {
            flags.push(row.clone());
        }
        rows.push(row);
    }
    Ok((rows, flags))
}

fn partition_after(s: &str, sep: char) -> String {
    s.split_once(sep).map(|(_, r)| r.to_string()).unwrap_or_default()
}

/// The arrivals of each (park, animation) logged by the plugin, in order of first appearance.
pub fn triggers(path: &str) -> Result<IndexMap<(String, String), Visits>, Error> {
    let mut out: IndexMap<(String, String), Visits> = IndexMap::new();
    let mut last: IndexMap<(String, String), i64> = IndexMap::new();
    for line in lines_of(path)? {
        let Some(m) = patterns().line.captures(&line) else { continue };
        if &m[2] != "trigger" {
            continue;
        }
        let (head, rest) = partition(&m[3], " | ");
        let (animation, park) = partition(rest, " | ");
        let tick = match values(head).get("tick") {
            Some(s) => int(s)?,
            None => 0,
        };
        let key = (strip(park).to_string(), strip(animation).to_string());
        let visits = out.entry(key.clone()).or_default();
        if visits.is_empty() || tick < last.get(&key).copied().unwrap_or(0) {
            visits.push(Vec::new());
        }
        if let Some(v) = visits.last_mut() {
            v.push(tick);
        }
        last.insert(key, tick);
    }
    Ok(out)
}

fn median(sorted: &[i64]) -> f64 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2] as f64
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) as f64 / 2.0
    }
}

/// (lap, intervals): the median gap between an arrival and the one `step` arrivals later, at the smallest
/// step whose gaps agree within 5%.
pub fn period(visits: &[Vec<i64>]) -> (Option<i64>, Vec<i64>) {
    for step in 1..5usize {
        let laps: Vec<i64> =
            visits.iter().flat_map(|v| (0..v.len().saturating_sub(step)).map(move |i| v[i + step] - v[i])).collect();
        if laps.is_empty() {
            break;
        }
        let mut sorted = laps.clone();
        sorted.sort_unstable();
        let lap = median(&sorted);
        let (lo, hi) = (sorted[0], sorted[sorted.len() - 1]);
        if (hi - lo) as f64 <= 0.05 * lap {
            return (Some(lap.round_ties_even() as i64), laps);
        }
    }
    let laps: Vec<i64> = visits.iter().flat_map(|v| v.windows(2).map(|w| w[1] - w[0])).collect();
    let lap = if laps.is_empty() {
        None
    } else {
        let mut sorted = laps.clone();
        sorted.sort_unstable();
        Some(median(&sorted).round_ties_even() as i64)
    };
    (lap, laps)
}

fn join(items: &[i64]) -> String {
    items.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
}

/// The trigger timings, and a profile entry for each animation that fired.
pub fn print_triggers(found: &IndexMap<(String, String), Visits>, out: &mut dyn Write) -> std::io::Result<()> {
    if found.is_empty() {
        return writeln!(
            out,
            "no trigger lines (install with mksequence.py --camera-log, on a plugin from 2026-10-30 on)"
        );
    }
    let mut keys: Vec<&(String, String)> = found.keys().collect();
    keys.sort();
    for key in keys {
        let (park, animation) = key;
        let visits = &found[key];
        let firsts: Vec<i64> = visits.iter().filter_map(|v| v.first().copied()).collect();
        let (lap, laps) = period(visits);
        let lap = lap.filter(|l| *l != 0);
        let lap_text = match lap {
            Some(l) => format!("{l} ticks ({:.1} s; {})", l as f64 / 40.0, join(&laps)),
            None => "unknown (one arrival)".to_string(),
        };
        let counts: Vec<String> = visits.iter().map(|v| v.len().to_string()).collect();
        writeln!(
            out,
            "{park} | {animation}: first {}; lap {lap_text}; arrivals per visit [{}]",
            join(&firsts),
            counts.join(", ")
        )?;
        let mut cue = format!("tick = {}, lead = 3, cut = true", firsts.iter().min().copied().unwrap_or(0));
        if let Some(l) = lap {
            cue.push_str(&format!(", every = {l}"));
        }
        let first_name = animation.split(" / ").next().unwrap_or("");
        writeln!(out, "  [animation.{}]\n  cue = {{{cue}}}", json_string(first_name))?;
    }
    Ok(())
}

/// Milliseconds as seconds with one decimal; empty when unknown.
pub fn sec(ms: Option<i64>) -> String {
    ms.map_or(String::new(), |ms| format!("{:.1}", ms as f64 / 1000.0))
}

/// What `main` was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub log: String,
    pub settings: Settings,
    pub all: bool,
    pub triggers: bool,
}

/// Runs the tool: the table (or the trigger list) goes to `out`; `Err` carries the message the tool exits with.
pub fn run(opts: &Options, out: &mut dyn Write) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Input(e.to_string());
    if opts.triggers {
        return print_triggers(&triggers(&opts.log)?, out).map_err(io);
    }
    let mut views = read(&opts.log, out)?;
    if views.is_empty() {
        return Err(Error::Input(format!(
            "no camera log lines in {} (install with mksequence.py --camera-log)",
            opts.log
        )));
    }
    let (mut rows, flags) = analyse(&mut views, &opts.settings)?;
    if !opts.all {
        let first = (views[0].park, views[0].view.clone());
        if let Some(i) = (1..views.len()).find(|&i| (views[i].park, &views[i].view) == (first.0, &first.1)) {
            rows.truncate(i);
        }
    }
    let widths = |c: [&str; 12], tail: &str| {
        format!(
            "{:<24} {:<6} {:<6} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}  {}",
            c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9], c[10], c[11], tail
        )
    };
    let head = widths(
        ["park", "view", "in by", "total s", "still s", "moving", "zoom", "px/s", "peak", "ticks", "rest s", "after"],
        "problems",
    );
    writeln!(out, "{head}").map_err(io)?;
    writeln!(out, "{}", "-".repeat(head.chars().count())).map_err(io)?;
    let mut park: Option<&str> = None;
    for r in &rows {
        let name: String = if park != Some(r.park.as_str()) { r.park.chars().take(24).collect() } else { String::new() };
        park = Some(r.park.as_str());
        let zoom = if r.moving.is_some() { r.zoom.clone() } else { String::new() };
        let speed = r.speed.map(|s| s.to_string()).unwrap_or_default();
        let peak = r.peak.map(|s| s.to_string()).unwrap_or_default();
        let share = r.tick_share.map(|s| format!("{}%", (100.0 * s).round_ties_even() as i64)).unwrap_or_default();
        let line = widths(
            [
                &name,
                &r.view,
                r.arrive,
                &sec(r.total),
                &sec(r.still),
                &sec(r.moving),
                &zoom,
                &speed,
                &peak,
                &share,
                &sec(r.rest),
                &sec(r.after_change),
            ],
            &r.problems.join(", "),
        );
        writeln!(out, "{line}").map_err(io)?;
    }
    let mut speeds: Vec<i64> = rows.iter().filter_map(|r| r.speed).collect();
    speeds.sort_unstable();
    let pans = rows.iter().filter(|r| r.moving.is_some()).count();
    writeln!(out).map_err(io)?;
    writeln!(
        out,
        "{} views, {pans} pans in one loop; {} views flagged over the whole log ({} views)",
        rows.len(),
        flags.len(),
        views.len()
    )
    .map_err(io)?;
    if let Some(&fastest) = speeds.last() {
        writeln!(out, "pan speed px/s: median {}, fastest {fastest}", speeds[speeds.len() / 2]).map_err(io)?;
    }
    writeln!(
        out,
        "columns: still = time before the camera moves; moving = pan time; zoom = travel zoom (a return pan's widest); \
         px/s = average screen speed, peak = fastest tick (its move x 40), ticks = ticks moved / 40 a second; rest = still at the next spot \
         before a change on arrival; after = shortest still after an angle/zoom change"
    )
    .map_err(io)?;
    Ok(())
}
