//! Numbers over groups of frames and over memory samples.

use std::collections::BTreeSet;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use spots::exact::ExactSum;

use crate::error::Result;
use crate::label::{Labelled, Motion};
use crate::log::{parse_load, Log, Sample};

pub const TICK_MS: f64 = 25.0;
/// An interval this long means at least one 40 fps frame was missed.
pub const MISSED_MS: f64 = 1.5 * TICK_MS;
const MB: f64 = 1024.0 * 1024.0;

/// `round(x, digits)`, halves to even on the exact binary value.
pub fn rnd(x: f64, digits: usize) -> f64 {
    viewgen::pyround::round_to(x, digits.min(400))
}

pub fn rnd_opt(x: Option<f64>, digits: usize) -> Option<f64> {
    x.map(|v| rnd(v, digits))
}

/// `sum()` of floats, compensated as Python's is since 3.12.
pub fn sum(values: impl Iterator<Item = f64>) -> f64 {
    values.exact_sum()
}

/// `statistics.fmean`, which sums exactly.
pub fn mean(values: &[f64]) -> f64 {
    sum(values.iter().copied()) / values.len() as f64
}

/// `statistics.median` of a non-empty list.
pub fn median(values: &[f64]) -> f64 {
    let mut s = values.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// The `p`th percentile (0 to 100) by linear interpolation, `None` for no values.
pub fn pct(values: &[f64], p: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut s = values.to_vec();
    s.sort_by(f64::total_cmp);
    let k = (s.len() - 1) as f64 * p / 100.0;
    let (lo, hi) = (k.floor(), k.ceil());
    let at = |i: f64| s.get(i.max(0.0) as usize).copied();
    if lo == hi {
        at(lo)
    } else {
        Some(at(lo)? + (at(hi)? - at(lo)?) * (k - lo))
    }
}

/// Numbers for a group of labelled frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameStats {
    pub frames: usize,
    pub seconds: f64,
    pub fps: Option<f64>,
    pub ticks_per_s: Option<f64>,
    pub interval_p50: Option<f64>,
    pub interval_p95: Option<f64>,
    pub interval_p99: Option<f64>,
    pub interval_max: Option<f64>,
    pub missed_share: Option<f64>,
    pub work_p50: Option<f64>,
    pub work_p95: Option<f64>,
    pub work_p99: Option<f64>,
    pub sim_mean: Option<f64>,
    pub sim_p95: Option<f64>,
    pub script_mean: Option<f64>,
    pub script_p95: Option<f64>,
    pub input_mean: Option<f64>,
    pub input_p95: Option<f64>,
    pub paint_mean: Option<f64>,
    pub paint_p95: Option<f64>,
    pub present_mean: Option<f64>,
    pub present_p95: Option<f64>,
}

/// The numbers a comparison looks at, in the order it reports them.
pub const HEADLINE: [&str; 10] = [
    "fps",
    "missed_share",
    "interval_p95",
    "work_p50",
    "work_p95",
    "sim_mean",
    "script_mean",
    "paint_mean",
    "present_mean",
    "ticks_per_s",
];

impl FrameStats {
    /// A headline number by name.
    pub fn headline(&self, name: &str) -> Option<f64> {
        match name {
            "fps" => self.fps,
            "missed_share" => self.missed_share,
            "interval_p95" => self.interval_p95,
            "work_p50" => self.work_p50,
            "work_p95" => self.work_p95,
            "sim_mean" => self.sim_mean,
            "script_mean" => self.script_mean,
            "paint_mean" => self.paint_mean,
            "present_mean" => self.present_mean,
            "ticks_per_s" => self.ticks_per_s,
            _ => None,
        }
    }
}

/// Numbers for a group of frames, `None` for no frames.
pub fn frame_stats(frames: &[&Labelled]) -> Option<FrameStats> {
    if frames.is_empty() {
        return None;
    }
    let intervals: Vec<f64> = frames.iter().map(|f| f.frame.interval).collect();
    let seconds = sum(intervals.iter().copied()) / 1000.0;
    let ticks = sum(frames.iter().map(|f| f.frame.ticks));
    let work: Vec<f64> = frames.iter().map(|f| f.work()).collect();
    let column = |pick: fn(&Labelled) -> f64| -> (Option<f64>, Option<f64>) {
        let vals: Vec<f64> = frames.iter().map(|f| pick(f)).collect();
        (Some(rnd(mean(&vals), 2)), rnd_opt(pct(&vals, 95.0), 2))
    };
    let (sim_mean, sim_p95) = column(Labelled::sim);
    let (script_mean, script_p95) = column(|f| f.frame.script);
    let (input_mean, input_p95) = column(|f| f.frame.input);
    let (paint_mean, paint_p95) = column(|f| f.frame.paint);
    let (present_mean, present_p95) = column(|f| f.frame.present);
    let n = frames.len() as f64;
    let rate = |x: f64| if seconds > 0.0 { Some(rnd(x / seconds, 1)) } else { None };
    Some(FrameStats {
        frames: frames.len(),
        seconds: rnd(seconds, 1),
        fps: rate(n),
        ticks_per_s: rate(ticks),
        interval_p50: rnd_opt(pct(&intervals, 50.0), 2),
        interval_p95: rnd_opt(pct(&intervals, 95.0), 2),
        interval_p99: rnd_opt(pct(&intervals, 99.0), 2),
        interval_max: Some(rnd(intervals.iter().copied().fold(f64::NEG_INFINITY, f64::max), 2)),
        missed_share: Some(rnd(intervals.iter().filter(|&&i| i > MISSED_MS).count() as f64 / n, 4)),
        work_p50: rnd_opt(pct(&work, 50.0), 2),
        work_p95: rnd_opt(pct(&work, 95.0), 2),
        work_p99: rnd_opt(pct(&work, 99.0), 2),
        sim_mean,
        sim_p95,
        script_mean,
        script_p95,
        input_mean,
        input_p95,
        paint_mean,
        paint_p95,
        present_mean,
        present_p95,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorstFrame {
    pub t_s: f64,
    pub interval: f64,
    pub park: Option<String>,
    pub view: Option<String>,
    pub zoom: i64,
    pub motion: Motion,
    pub switch: bool,
    pub sim: f64,
    pub script: f64,
    pub input: f64,
    pub paint: f64,
    pub present: f64,
}

/// The `n` frames with the longest intervals, longest first (ties in log order).
pub fn worst_frames(frames: &[&Labelled], n: usize) -> Vec<WorstFrame> {
    let mut order: Vec<&&Labelled> = frames.iter().collect();
    order.sort_by(|a, b| b.frame.interval.partial_cmp(&a.frame.interval).unwrap_or(std::cmp::Ordering::Equal));
    order
        .into_iter()
        .take(n)
        .map(|f| WorstFrame {
            t_s: rnd(f.frame.t / 1000.0, 1),
            interval: rnd(f.frame.interval, 2),
            park: f.labels.park.clone(),
            view: f.labels.view.clone(),
            zoom: f.frame.zoom,
            motion: f.labels.motion,
            switch: f.labels.switch,
            sim: rnd(f.sim(), 2),
            script: rnd(f.frame.script, 2),
            input: rnd(f.frame.input, 2),
            paint: rnd(f.frame.paint, 2),
            present: rnd(f.frame.present, 2),
        })
        .collect()
}

/// Slope and intercept of the least-squares line, or `None` for fewer than three points or no spread in x.
pub fn linear_fit(xs: &[f64], ys: &[f64]) -> Option<(f64, f64)> {
    if xs.len() < 3 {
        return None;
    }
    let (mx, my) = (mean(xs), mean(ys));
    let sxx = sum(xs.iter().map(|x| (x - mx).powi(2)));
    if sxx == 0.0 {
        return None;
    }
    let slope = sum(xs.iter().zip(ys).map(|(x, y)| (x - mx) * (y - my))) / sxx;
    Some((slope, my - slope * mx))
}

/// Pearson's r, `None` for fewer than three points or a constant series.
pub fn correlation(xs: &[f64], ys: &[f64]) -> Option<f64> {
    if xs.len() < 3 || xs.len() != ys.len() {
        return None;
    }
    let (mx, my) = (mean(xs), mean(ys));
    let sxy = sum(xs.iter().zip(ys).map(|(x, y)| (x - mx) * (y - my)));
    let sxx = sum(xs.iter().map(|x| (x - mx) * (x - mx)));
    let syy = sum(ys.iter().map(|y| (y - my) * (y - my)));
    let scale = (sxx * syy).sqrt();
    if scale == 0.0 {
        return None;
    }
    Some(sxy / scale)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryStats {
    pub samples: usize,
    pub hours: f64,
    pub private_mb_first: f64,
    pub private_mb_last: f64,
    pub private_mb_max: f64,
    pub private_mb_per_hour: Option<f64>,
    pub private_mb_per_switch: Option<f64>,
    pub working_mb_last: f64,
    pub handles_first: i64,
    pub handles_last: i64,
    pub gdi_first: i64,
    pub gdi_last: i64,
    pub js_mb_first: f64,
    pub js_mb_last: f64,
    pub js_mb_per_hour: Option<f64>,
    pub img_used_last: i64,
    pub img_largest_free_min: i64,
    pub img_free_runs_max: i64,
    pub switches: usize,
    pub revisit_private_mb: IndexMap<String, Vec<f64>>,
    pub growing_on_revisit: Vec<String>,
}

/// Growth per hour and per park switch, the image list and the script heap, and the working set on each
/// revisit of a park; `None` for a log without samples.
pub fn memory_stats(log: &Log, warmup_s: f64) -> Result<Option<MemoryStats>> {
    let after_warmup: Vec<&Sample> = log.samples.iter().filter(|s| s.t >= warmup_s * 1000.0).collect();
    let samples: Vec<&Sample> = if after_warmup.is_empty() { log.samples.iter().collect() } else { after_warmup };
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return Ok(None);
    };
    let mut loads: Vec<f64> = log.events.iter().filter(|e| e.kind == "load").map(|e| e.t).collect();
    loads.sort_by(f64::total_cmp);
    let hours: Vec<f64> = samples.iter().map(|s| s.t / 3_600_000.0).collect();
    let private: Vec<f64> = samples.iter().map(|s| s.private as f64 / MB).collect();
    let slope_h = linear_fit(&hours, &private).map(|f| f.0);
    let switches: Vec<f64> = samples.iter().map(|s| loads.iter().filter(|&&t| t <= s.t).count() as f64).collect();
    let distinct = {
        let mut d = switches.clone();
        d.sort_by(f64::total_cmp);
        d.dedup();
        d.len()
    };
    let slope_sw = if distinct > 2 { linear_fit(&switches, &private).map(|f| f.0) } else { None };
    let js: Vec<f64> = samples.iter().map(|s| s.js_malloc as f64 / MB).collect();
    let js_slope = linear_fit(&hours, &js).map(|f| f.0);

    let mut revisits: IndexMap<String, Vec<f64>> = IndexMap::new();
    for &t in &loads {
        let park = match log.events.iter().find(|e| e.kind == "load" && e.t == t) {
            Some(e) => Some(parse_load(&e.text)?.0),
            None => None,
        };
        let after = samples.iter().find(|s| s.t >= t);
        if let (Some(park), Some(after)) = (park.filter(|p| !p.is_empty()), after) {
            revisits.entry(park).or_default().push(rnd(after.private as f64 / MB, 1));
        }
    }
    let growing: BTreeSet<&String> =
        revisits.iter().filter(|(_, v)| v.len() >= 3 && v.windows(2).all(|w| w[1] > w[0])).map(|(p, _)| p).collect();
    Ok(Some(MemoryStats {
        samples: samples.len(),
        hours: rnd(hours[hours.len() - 1] - hours[0], 2),
        private_mb_first: rnd(private[0], 1),
        private_mb_last: rnd(private[private.len() - 1], 1),
        private_mb_max: rnd(private.iter().copied().fold(f64::NEG_INFINITY, f64::max), 1),
        private_mb_per_hour: rnd_opt(slope_h, 1),
        private_mb_per_switch: rnd_opt(slope_sw, 3),
        working_mb_last: rnd(last.working as f64 / MB, 1),
        handles_first: first.handles,
        handles_last: last.handles,
        gdi_first: first.gdi,
        gdi_last: last.gdi,
        js_mb_first: rnd(js[0], 2),
        js_mb_last: rnd(js[js.len() - 1], 2),
        js_mb_per_hour: rnd_opt(js_slope, 2),
        img_used_last: last.img_used,
        img_largest_free_min: samples.iter().map(|s| s.img_largest).min().unwrap_or(0),
        img_free_runs_max: samples.iter().map(|s| s.img_free_runs).max().unwrap_or(0),
        switches: loads.len(),
        revisit_private_mb: revisits.iter().filter(|(_, v)| v.len() >= 2).map(|(p, v)| (p.clone(), v.clone())).collect(),
        growing_on_revisit: growing.into_iter().cloned().collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_interpolate() {
        assert_eq!(pct(&[1.0, 2.0, 3.0, 4.0], 50.0), Some(2.5));
        assert_eq!(pct(&[], 50.0), None);
    }

    #[test]
    fn fit_needs_spread() {
        assert!(linear_fit(&[0.0, 0.0, 0.0], &[1.0, 2.0, 3.0]).is_none());
        let (slope, _) = linear_fit(&[0.0, 1.0, 2.0], &[1.0, 3.0, 5.0]).unwrap();
        assert!((slope - 2.0).abs() < 1e-12);
    }
}
