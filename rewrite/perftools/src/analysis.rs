//! One perf log's numbers, a run folder's cells and repeats, and the comparison of two runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use parkdata::pytext;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::label::{label_frames, sim_size, Labelled, Motion, SimCounts};
use crate::log::{parse_load, read_log, Log};
use crate::stats::{
    correlation, frame_stats, linear_fit, median, memory_stats, rnd, rnd_opt, worst_frames, FrameStats, MemoryStats, WorstFrame,
    HEADLINE,
};

/// A view of a park at a zoom level: park, view, zoom.
type ViewKey = (Option<String>, Option<String>, i64);

/// The cells of a run: cell, group, headline number.
pub type Cells = IndexMap<String, IndexMap<String, IndexMap<String, Headline>>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParkStats {
    #[serde(flatten)]
    pub stats: FrameStats,
    pub by_zoom: IndexMap<String, FrameStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewStats {
    pub park: Option<String>,
    pub view: Option<String>,
    pub zoom: i64,
    #[serde(flatten)]
    pub stats: FrameStats,
}

/// A park load: when, which park, and the stage times the engine wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Switch {
    pub t_s: f64,
    pub park: String,
    #[serde(flatten)]
    pub stages: IndexMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogAnalysis {
    pub config: IndexMap<String, String>,
    pub frames_total: usize,
    pub frames_kept: usize,
    pub bad_lines: usize,
    pub ended: String,
    pub groups: IndexMap<String, FrameStats>,
    pub parks: IndexMap<String, ParkStats>,
    pub sim_size: IndexMap<String, SimCounts>,
    pub fits: IndexMap<String, Option<f64>>,
    pub worst_views: Vec<ViewStats>,
    pub worst_frames: Vec<WorstFrame>,
    pub switches: Vec<Switch>,
    pub switch_frames: Vec<f64>,
    pub memory: Option<MemoryStats>,
}

/// A cell's repeat: the log's numbers with the cell's own record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    #[serde(flatten)]
    pub analysis: LogAnalysis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<Value>,
}

/// A headline number over the repeats of a cell: the median and how far the repeats lie apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Headline {
    pub median: Option<f64>,
    pub spread: f64,
    pub n: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareRow {
    pub cell: String,
    pub group: String,
    pub metric: String,
    pub a: f64,
    pub b: f64,
    pub change_pct: Option<f64>,
    pub noise: f64,
    pub verdict: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub with: String,
    pub rows: Vec<CompareRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub run: String,
    pub warmup_s: f64,
    pub cells: Cells,
    #[serde(default)]
    pub details: IndexMap<String, Detail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<Comparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairs: Option<Vec<CompareRow>>,
}

/// The park load events as switches.
pub fn switches(log: &Log) -> Result<Vec<Switch>> {
    log.events
        .iter()
        .filter(|e| e.kind == "load")
        .map(|e| {
            let (park, stages) = parse_load(&e.text)?;
            Ok(Switch { t_s: rnd(e.t / 1000.0, 1), park, stages })
        })
        .collect()
}

fn zoom_group(z: i64, motion: Motion) -> String {
    format!("zoom {z} {}", motion.word())
}

/// Everything the report holds about one log.
pub fn analyse_log(log: &Log, warmup_s: f64) -> Result<LogAnalysis> {
    let frames = label_frames(log, warmup_s);
    let kept: Vec<&Labelled> = frames.iter().filter(|f| f.labels.keep).collect();
    let play: Vec<&Labelled> = kept.iter().copied().filter(|f| !f.labels.switch).collect();
    let mut groups: IndexMap<String, Option<FrameStats>> = IndexMap::new();
    groups.insert("all".into(), frame_stats(&play));
    let motions = [Motion::Still, Motion::Pan];
    for motion in motions {
        let of: Vec<&Labelled> = play.iter().copied().filter(|f| f.labels.motion == motion).collect();
        groups.insert(motion.word().into(), frame_stats(&of));
    }
    let zooms: BTreeSet<i64> = play.iter().map(|f| f.frame.zoom).collect();
    for &z in &zooms {
        for motion in motions {
            let of: Vec<&Labelled> = play.iter().copied().filter(|f| f.frame.zoom == z && f.labels.motion == motion).collect();
            groups.insert(zoom_group(z, motion), frame_stats(&of));
        }
    }
    let overview: Vec<&Labelled> = play.iter().copied().filter(|f| f.labels.overview).collect();
    groups.insert("overview".into(), frame_stats(&overview));
    let groups: IndexMap<String, FrameStats> = groups.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect();

    let names: BTreeSet<&String> = play.iter().filter_map(|f| f.labels.park.as_ref()).filter(|p| !p.is_empty()).collect();
    let mut parks: IndexMap<String, ParkStats> = IndexMap::new();
    for park in names {
        let pf: Vec<&Labelled> = play.iter().copied().filter(|f| f.labels.park.as_ref() == Some(park)).collect();
        let Some(stats) = frame_stats(&pf) else { continue };
        let by_zoom = pf
            .iter()
            .map(|f| f.frame.zoom)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|z| frame_stats(&pf.iter().copied().filter(|f| f.frame.zoom == z).collect::<Vec<_>>()).map(|s| (z.to_string(), s)))
            .collect();
        parks.insert(park.clone(), ParkStats { stats, by_zoom });
    }

    let mut by_view: IndexMap<ViewKey, Vec<&Labelled>> = IndexMap::new();
    for f in &play {
        by_view.entry((f.labels.park.clone(), f.labels.view.clone(), f.frame.zoom)).or_default().push(f);
    }
    let mut views: Vec<ViewStats> = by_view
        .into_iter()
        .filter_map(|((park, view, zoom), vf)| frame_stats(&vf).filter(|s| s.frames >= 40).map(|stats| ViewStats { park, view, zoom, stats }))
        .collect();
    let weight = |v: &ViewStats| v.stats.work_p95.unwrap_or(0.0);
    views.sort_by(|a, b| weight(b).partial_cmp(&weight(a)).unwrap_or(std::cmp::Ordering::Equal));
    views.truncate(10);

    let sizes = sim_size(log);
    let mut fits: IndexMap<String, Option<f64>> = IndexMap::new();
    let with_size: Vec<&String> = parks.keys().filter(|p| sizes.contains_key(*p)).collect();
    if with_size.len() >= 3 {
        let sim: Vec<f64> = with_size.iter().map(|p| parks[*p].stats.sim_mean.unwrap_or(f64::NAN)).collect();
        let entities: Vec<f64> = with_size.iter().map(|p| sizes[*p].entities as f64).collect();
        let guests: Vec<f64> = with_size.iter().map(|p| sizes[*p].guests as f64).collect();
        fits.insert("sim_vs_entities_r".into(), rnd_opt(correlation(&entities, &sim), 3));
        fits.insert("sim_ms_per_1000_entities".into(), rnd_opt(linear_fit(&entities, &sim).map(|f| f.0 * 1000.0), 3));
        fits.insert("sim_vs_guests_r".into(), rnd_opt(correlation(&guests, &sim), 3));
    }

    Ok(LogAnalysis {
        config: log.config.clone(),
        frames_total: frames.len(),
        frames_kept: kept.len(),
        bad_lines: log.bad_lines,
        ended: log.events.iter().rev().find(|e| e.kind == "quit" || e.kind == "exit").map_or("unknown", |e| e.kind.as_str()).to_owned(),
        groups,
        parks,
        sim_size: sizes,
        fits,
        worst_views: views,
        worst_frames: worst_frames(&play, 5),
        switches: switches(log)?,
        switch_frames: kept.iter().filter(|f| f.labels.switch).map(|f| rnd(f.frame.interval, 2)).collect(),
        memory: memory_stats(log, warmup_s)?,
    })
}

/// One perf log of a run: its cell, repeat and cell record.
#[derive(Debug, Clone, PartialEq)]
pub struct CellLog {
    pub cell: String,
    pub repeat: i64,
    pub log: PathBuf,
    pub meta: Value,
}

fn logs_below(folder: &Path, out: &mut Vec<CellLog>) -> Result<()> {
    let Ok(read) = std::fs::read_dir(folder) else { return Ok(()) };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut has_log = false;
    let mut has_meta = false;
    for entry in read.flatten() {
        let path = entry.path();
        let is_dir = path.is_dir();
        let is_link = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if is_dir {
            if !is_link {
                dirs.push(path);
            }
        } else {
            match entry.file_name().to_str() {
                Some("perf.log") => has_log = true,
                Some("cell.json") => has_meta = true,
                _ => {}
            }
        }
    }
    if has_log {
        let meta = if has_meta {
            serde_json::from_slice(&std::fs::read(folder.join("cell.json"))?)?
        } else {
            Value::Object(Default::default())
        };
        let object = meta.as_object().ok_or_else(|| Error::value("cell.json is not an object"))?;
        let name = match object.get("cell") {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            _ => folder.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()),
        };
        let repeat = match object.get("repeat") {
            None => 0,
            Some(v) => parkdata::pyval::to_int(v)?,
        };
        out.push(CellLog { cell: name, repeat, log: folder.join("perf.log"), meta });
    }
    dirs.sort();
    for dir in dirs {
        logs_below(&dir, out)?;
    }
    Ok(())
}

/// The logs of a run folder, by cell name and repeat, or the one log file.
pub fn find_cells(path: &Path) -> Result<Vec<CellLog>> {
    if path.is_file() {
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        return Ok(vec![CellLog {
            cell: pytext::splitext(&name).0.to_owned(),
            repeat: 0,
            log: path.to_path_buf(),
            meta: Value::Object(Default::default()),
        }]);
    }
    let mut out = Vec::new();
    logs_below(path, &mut out)?;
    out.sort_by(|a, b| (&a.cell, a.repeat).cmp(&(&b.cell, b.repeat)));
    Ok(out)
}

/// Repeats of one cell: the median of each headline number per group, and its spread.
pub fn summarise_cell(results: &[&LogAnalysis]) -> IndexMap<String, IndexMap<String, Headline>> {
    let mut collected: IndexMap<String, IndexMap<String, Vec<f64>>> = IndexMap::new();
    for r in results {
        for (group, stats) in &r.groups {
            for key in HEADLINE {
                if let Some(v) = stats.headline(key) {
                    collected.entry(group.clone()).or_default().entry(key.to_owned()).or_default().push(v);
                }
            }
        }
    }
    collected
        .into_iter()
        .map(|(group, metrics)| {
            let metrics = metrics
                .into_iter()
                .map(|(key, v)| {
                    let (lo, hi) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| (lo.min(x), hi.max(x)));
                    (key, Headline { median: Some(rnd(median(&v), 4)), spread: rnd(hi - lo, 4), n: v.len() })
                })
                .collect();
            (group, metrics)
        })
        .collect()
}

/// Analyses a run folder, or one log, and gathers the cells' summaries and every repeat's details.
pub fn analyse_run(path: &Path, warmup_s: f64) -> Result<Report> {
    let mut by_cell: IndexMap<String, Vec<LogAnalysis>> = IndexMap::new();
    let mut details: IndexMap<String, Detail> = IndexMap::new();
    for cell in find_cells(path)? {
        let analysis = analyse_log(&read_log(&cell.log)?, warmup_s)?;
        let exit = cell.meta.get("exit").cloned().unwrap_or(Value::Null);
        by_cell.entry(cell.cell.clone()).or_default().push(analysis.clone());
        details.insert(
            format!("{}#{}", cell.cell, cell.repeat),
            Detail { analysis, repeat: Some(cell.repeat), meta: Some(cell.meta), exit: Some(exit) },
        );
    }
    let meta_path = path.join("run.json");
    let meta = if path.is_dir() && meta_path.exists() { Some(serde_json::from_slice(&std::fs::read(meta_path)?)?) } else { None };
    Ok(Report {
        run: pytext::abspath(&pytext::path_text(path)),
        warmup_s,
        cells: by_cell.iter().map(|(name, rs)| (name.clone(), summarise_cell(&rs.iter().collect::<Vec<_>>()))).collect(),
        details,
        meta,
        comparison: None,
        pairs: None,
    })
}

/// Higher is better for frames and ticks per second, lower for every other headline number.
fn higher_is_better(metric: &str) -> bool {
    matches!(metric, "fps" | "ticks_per_s")
}

/// Cells present in both runs: per group and headline number, B against A.
pub fn compare(a: &Cells, b: &Cells, threshold_pct: f64) -> Vec<CompareRow> {
    let mut rows = Vec::new();
    let cells_a: BTreeMap<&String, _> = a.iter().collect();
    let cells_b: BTreeMap<&String, _> = b.iter().collect();
    for (cell, groups_a) in &cells_a {
        let Some(groups_b) = cells_b.get(cell) else { continue };
        let groups_a: BTreeMap<&String, _> = groups_a.iter().collect();
        let groups_b: BTreeMap<&String, _> = groups_b.iter().collect();
        for (group, ga) in &groups_a {
            let Some(gb) = groups_b.get(group) else { continue };
            for key in HEADLINE {
                let (Some(ha), Some(hb)) = (ga.get(key), gb.get(key)) else { continue };
                let (Some(va), Some(vb)) = (ha.median, hb.median) else { continue };
                let diff = vb - va;
                let rel = if va != 0.0 { Some(diff / va * 100.0) } else { None };
                let noise = ha.spread.max(hb.spread);
                let verdict = match rel {
                    Some(r) if diff.abs() > noise && r.abs() >= threshold_pct => {
                        if (diff > 0.0) == higher_is_better(key) {
                            "better"
                        } else {
                            "worse"
                        }
                    }
                    _ => "same",
                };
                rows.push(CompareRow {
                    cell: (*cell).clone(),
                    group: (*group).clone(),
                    metric: key.to_owned(),
                    a: va,
                    b: vb,
                    change_pct: rnd_opt(rel, 1),
                    noise,
                    verdict: verdict.to_owned(),
                });
            }
        }
    }
    rows
}

/// Suite-defined A/B pairs inside one run: `[[cell A, cell B], ...]`.
pub fn compare_pairs(cells: &Cells, pairs: &[(String, String)], threshold_pct: f64) -> Vec<CompareRow> {
    let mut out = Vec::new();
    for (ca, cb) in pairs {
        if let (Some(a), Some(b)) = (cells.get(ca), cells.get(cb)) {
            let one = |c: &IndexMap<String, IndexMap<String, Headline>>| -> Cells { IndexMap::from([("x".to_owned(), c.clone())]) };
            for mut row in compare(&one(a), &one(b), threshold_pct) {
                row.cell = format!("{ca} → {cb}");
                out.push(row);
            }
        }
    }
    out
}

/// A report kept as a baseline: the JSON file, when the path names one.
pub fn load_report(path: &Path) -> Result<Option<Value>> {
    if path.to_string_lossy().ends_with(".json") && path.is_file() {
        return Ok(Some(serde_json::from_slice(&std::fs::read(path)?)?));
    }
    Ok(None)
}
