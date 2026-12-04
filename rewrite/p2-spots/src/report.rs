//! The scoring stage's answer, as the check reads it.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::bounds::Bounds;
use crate::picks::Pick;
use crate::pool::{Candidate, Overview, Pool};

#[derive(Serialize)]
struct BoundsOut {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    z0: i64,
    z1: i64,
    cx: f64,
    cy: f64,
    zm: i64,
}

impl From<&Bounds> for BoundsOut {
    fn from(b: &Bounds) -> Self {
        BoundsOut { x0: b.x0, y0: b.y0, x1: b.x1, y1: b.y1, z0: b.z0, z1: b.z1, cx: b.cx, cy: b.cy, zm: b.zm }
    }
}

#[derive(Serialize)]
struct OverviewOut {
    x: i64,
    y: i64,
    z: i64,
    zoom: i32,
}

impl From<&Overview> for OverviewOut {
    fn from(o: &Overview) -> Self {
        OverviewOut { x: o.x, y: o.y, z: o.z, zoom: o.zoom }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CandidateOut {
    score: f64,
    aim: [f64; 3],
    cell: i64,
    rotation: Option<u32>,
    spot_score: f64,
    seen: f64,
    active: f64,
    spot: [f64; 3],
    fill: f64,
}

impl From<&Candidate> for CandidateOut {
    fn from(c: &Candidate) -> Self {
        CandidateOut {
            score: c.score,
            aim: c.aim,
            cell: c.cell,
            rotation: c.rotation,
            spot_score: c.spot_score,
            seen: c.seen,
            active: c.active,
            spot: c.spot,
            fill: c.fill,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickOut {
    zoom: i32,
    cell: i64,
    rotation: i64,
    spot: [f64; 3],
    x: i64,
    y: i64,
    z: i64,
    rank: f64,
    lead: Option<f64>,
    hold_score: f64,
}

impl From<&Pick> for PickOut {
    fn from(p: &Pick) -> Self {
        PickOut {
            zoom: p.zoom,
            cell: p.candidate.cell,
            rotation: p.rotation,
            spot: p.candidate.spot,
            x: p.x,
            y: p.y,
            z: p.z,
            rank: p.rank,
            lead: p.lead,
            hold_score: p.hold_score,
        }
    }
}

/// What a park with content answers beyond `bounds`.
#[derive(Serialize)]
struct Content {
    size: i64,
    detailed: usize,
}

#[derive(Serialize)]
pub struct Report {
    bounds: Option<BoundsOut>,
    #[serde(flatten)]
    content: Option<Content>,
    overview: Option<OverviewOut>,
    levels: BTreeMap<i32, Vec<CandidateOut>>,
    picks: Vec<PickOut>,
}

impl Report {
    pub fn empty() -> Report {
        Report { bounds: None, content: None, overview: None, levels: BTreeMap::new(), picks: Vec::new() }
    }

    pub fn new(pool: &Pool, picks: &[Pick]) -> Report {
        Report {
            bounds: Some((&pool.bounds).into()),
            content: Some(Content { size: pool.size, detailed: pool.detailed.len() }),
            overview: Some((&pool.overview).into()),
            levels: pool.levels.iter().map(|(&z, cs)| (z, cs.iter().map(CandidateOut::from).collect())).collect(),
            picks: picks.iter().map(PickOut::from).collect(),
        }
    }
}
