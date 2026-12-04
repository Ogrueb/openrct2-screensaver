//! The report's text: tables and the per-cell sections.

use std::collections::BTreeMap;

use parkdata::pyjson::float_repr;
use pipeline::text::{percent_g, python_str};
use serde_json::Value;

use crate::analysis::{CompareRow, Detail, Report};
use crate::stats::{pct, FrameStats};

/// One table cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Missing,
    Int(i64),
    Float(f64),
    Text(String),
}

impl From<Option<f64>> for Cell {
    fn from(v: Option<f64>) -> Self {
        v.map_or(Cell::Missing, Cell::Float)
    }
}

impl From<f64> for Cell {
    fn from(v: f64) -> Self {
        Cell::Float(v)
    }
}

impl From<usize> for Cell {
    fn from(v: usize) -> Self {
        Cell::Int(i64::try_from(v).unwrap_or(i64::MAX))
    }
}

impl From<i64> for Cell {
    fn from(v: i64) -> Self {
        Cell::Int(v)
    }
}

impl From<Option<i64>> for Cell {
    fn from(v: Option<i64>) -> Self {
        v.map_or(Cell::Missing, Cell::Int)
    }
}

impl From<&str> for Cell {
    fn from(v: &str) -> Self {
        Cell::Text(v.to_owned())
    }
}

impl From<&Option<String>> for Cell {
    fn from(v: &Option<String>) -> Self {
        v.as_deref().map_or(Cell::Missing, Cell::from)
    }
}

/// A cell as text: a dash for nothing, floats to `digits` places.
pub fn fmt(cell: &Cell, digits: usize) -> String {
    match cell {
        Cell::Missing => "–".to_owned(),
        Cell::Int(i) => i.to_string(),
        Cell::Float(f) if f.is_nan() => "nan".to_owned(),
        Cell::Float(f) => format!("{f:.digits$}"),
        Cell::Text(s) => s.clone(),
    }
}

fn fmt1(v: Option<f64>) -> String {
    fmt(&v.into(), 1)
}

/// A markdown table.
pub fn table(header: &[&str], rows: &[Vec<Cell>]) -> String {
    let mut lines = vec![format!("| {} |", header.join(" | ")), format!("|{}", "---|".repeat(header.len()))];
    lines.extend(rows.iter().map(|row| format!("| {} |", row.iter().map(|c| fmt(c, 1)).collect::<Vec<_>>().join(" | "))));
    lines.join("\n")
}

fn exit_note(exit: Option<&Value>) -> String {
    let shown = match exit {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    };
    match exit {
        Some(v) if shown => format!("; exit code {}", python_str(v)),
        _ => String::new(),
    }
}

fn detail_section(out: &mut Vec<String>, key: &str, d: &Detail) {
    let a = &d.analysis;
    out.push(format!("## {key}"));
    out.push(String::new());
    if !a.config.is_empty() {
        let mut items: Vec<(&String, &String)> = a.config.iter().collect();
        items.sort();
        out.push(format!("Config: {}", items.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")));
        out.push(String::new());
    }
    out.push(format!("Frames kept {} of {}; ended by {}{}.", a.frames_kept, a.frames_total, a.ended, exit_note(d.exit.as_ref())));
    out.push(String::new());
    let zoom_rows: Vec<Vec<Cell>> = a
        .groups
        .iter()
        .filter(|(g, st)| (g.starts_with("zoom") || *g == "overview") && st.frames >= 40)
        .map(|(g, st)| {
            vec![
                g.as_str().into(),
                st.frames.into(),
                st.fps.into(),
                st.missed_share.into(),
                st.work_p50.into(),
                st.work_p95.into(),
                st.sim_mean.into(),
                st.paint_mean.into(),
                st.present_mean.into(),
            ]
        })
        .collect();
    if !zoom_rows.is_empty() {
        out.push(table(&["group", "frames", "fps", "missed", "work p50", "work p95", "sim", "paint", "present"], &zoom_rows));
        out.push(String::new());
    }
    if !a.parks.is_empty() {
        let mut parks: Vec<(&String, &FrameStats)> = a.parks.iter().map(|(p, s)| (p, &s.stats)).collect();
        parks.sort_by(|x, y| {
            let key = |s: &FrameStats| s.work_p95.unwrap_or(0.0);
            key(y.1).partial_cmp(&key(x.1)).unwrap_or(std::cmp::Ordering::Equal)
        });
        let rows: Vec<Vec<Cell>> = parks
            .iter()
            .map(|(park, st)| {
                let size = a.sim_size.get(*park);
                vec![
                    park.as_str().into(),
                    size.map(|s| s.guests).into(),
                    size.map(|s| s.vehicles).into(),
                    size.map(|s| s.entities).into(),
                    st.fps.into(),
                    st.missed_share.into(),
                    st.work_p95.into(),
                    st.sim_mean.into(),
                    st.paint_mean.into(),
                ]
            })
            .collect();
        out.push("Parks, slowest first:".into());
        out.push(String::new());
        out.push(table(&["park", "guests", "vehicles", "entities", "fps", "missed", "work p95", "sim", "paint"], &rows));
        out.push(String::new());
    }
    if !a.fits.is_empty() {
        let items: Vec<String> = a
            .fits
            .iter()
            .map(|(k, v)| format!("{k} {}", v.map_or("None".to_owned(), float_repr)))
            .collect();
        out.push(format!("Simulation against size: {}", items.join(", ")));
        out.push(String::new());
    }
    if !a.worst_views.is_empty() {
        let rows: Vec<Vec<Cell>> = a
            .worst_views
            .iter()
            .take(5)
            .map(|v| {
                vec![
                    (&v.park).into(),
                    (&v.view).into(),
                    v.zoom.into(),
                    v.stats.work_p95.into(),
                    v.stats.missed_share.into(),
                    v.stats.paint_mean.into(),
                    v.stats.sim_mean.into(),
                ]
            })
            .collect();
        out.push("Slowest views:".into());
        out.push(String::new());
        out.push(table(&["park", "view", "zoom", "work p95", "missed", "paint", "sim"], &rows));
        out.push(String::new());
    }
    if !a.switches.is_empty() {
        let totals: Vec<f64> = a.switches.iter().filter_map(|s| s.stages.get("total").copied()).collect();
        let max_total = totals.iter().copied().reduce(f64::max);
        let max_frame = a.switch_frames.iter().copied().reduce(f64::max);
        out.push(format!(
            "Park switches: {}, main-thread total p50 {} ms, max {} ms; switch frames p50 {} ms, max {} ms.",
            a.switches.len(),
            fmt1(pct(&totals, 50.0)),
            fmt1(max_total),
            fmt1(pct(&a.switch_frames, 50.0)),
            fmt1(max_frame)
        ));
        out.push(String::new());
    }
    if let Some(m) = &a.memory {
        let two = |v: f64| fmt(&Cell::Float(v), 2);
        out.push(format!(
            "Memory over {} h: private {} → {} MB ({} MB/h, {} MB per switch over {} switches), QuickJS {} → {} MB, image list largest \
             free run min {}, handles {} → {}, GDI {} → {}.",
            two(m.hours),
            fmt1(Some(m.private_mb_first)),
            fmt1(Some(m.private_mb_last)),
            fmt1(m.private_mb_per_hour),
            fmt(&m.private_mb_per_switch.into(), 3),
            m.switches,
            two(m.js_mb_first),
            two(m.js_mb_last),
            m.img_largest_free_min,
            m.handles_first,
            m.handles_last,
            m.gdi_first,
            m.gdi_last
        ));
        out.push(String::new());
        if !m.growing_on_revisit.is_empty() {
            out.push(format!("Grows on every revisit: {}", m.growing_on_revisit.join(", ")));
            out.push(String::new());
        }
    }
}

/// The report as markdown, with the comparison and the A/B pairs when there are any.
pub fn markdown(report: &Report, comparison: Option<&[CompareRow]>, pairs: Option<&[CompareRow]>) -> String {
    let mut out: Vec<String> = vec![
        "# Performance report".into(),
        String::new(),
        format!("Run: `{}` (warm-up {} s left out).", report.run, percent_g(report.warmup_s)),
        String::new(),
    ];
    if let Some(Value::Object(meta)) = report.meta.as_ref().filter(|m| !m.is_null()) {
        if !meta.is_empty() {
            let items: Vec<String> = meta
                .iter()
                .filter(|(_, v)| matches!(v, Value::String(_) | Value::Number(_) | Value::Bool(_)))
                .map(|(k, v)| format!("{k} {}", python_str(v)))
                .collect();
            out.push(format!("Machine and build: {}", items.join(", ")));
            out.push(String::new());
        }
    }
    out.push("## Cells".into());
    out.push(String::new());
    out.push(
        "Medians over repeats; work = time spent per frame (simulation, plugin, input, paint, present), against a 25 ms budget. \
         Missed = share of frames over 37.5 ms."
            .into(),
    );
    out.push(String::new());
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let cells: BTreeMap<_, _> = report.cells.iter().collect();
    for (cell, groups) in cells {
        for g in ["all", "still", "pan"] {
            let Some(m) = groups.get(g) else { continue };
            let median = |k: &str| -> Cell { m.get(k).and_then(|h| h.median).into() };
            let mut row: Vec<Cell> = vec![cell.as_str().into(), g.into()];
            row.extend(
                ["fps", "missed_share", "work_p50", "work_p95", "sim_mean", "script_mean", "paint_mean", "present_mean", "ticks_per_s"]
                    .iter()
                    .map(|k| median(k)),
            );
            row.push(m.values().map(|h| h.n).max().unwrap_or(0).into());
            rows.push(row);
        }
    }
    out.push(table(
        &["cell", "group", "fps", "missed", "work p50", "work p95", "sim", "plugin", "paint", "present", "ticks/s", "runs"],
        &rows,
    ));
    out.push(String::new());

    let details: BTreeMap<_, _> = report.details.iter().collect();
    for (key, d) in details {
        detail_section(&mut out, key, d);
    }

    for (title, rows) in [("Comparison with the earlier run", comparison), ("A/B pairs", pairs)] {
        let Some(rows) = rows.filter(|r| !r.is_empty()) else { continue };
        let changed: Vec<&CompareRow> = rows.iter().filter(|r| r.verdict != "same").collect();
        out.push(format!("## {title}"));
        out.push(String::new());
        out.push(format!(
            "{} numbers compared, {} changed beyond the repeats' spread and the threshold.",
            rows.len(),
            changed.len()
        ));
        out.push(String::new());
        if !changed.is_empty() {
            let body: Vec<Vec<Cell>> = changed
                .iter()
                .map(|r| {
                    vec![
                        r.cell.as_str().into(),
                        r.group.as_str().into(),
                        r.metric.as_str().into(),
                        r.a.into(),
                        r.b.into(),
                        r.change_pct.into(),
                        r.verdict.as_str().into(),
                    ]
                })
                .collect();
            out.push(table(&["cell", "frames", "metric", "A", "B", "change %", "verdict"], &body));
            out.push(String::new());
        }
    }
    out.join("\n") + "\n"
}
