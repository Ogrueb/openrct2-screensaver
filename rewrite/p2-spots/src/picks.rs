//! Choosing the close-ups: the view budget, spacing between views, and the hold scores that go with them.

use crate::error::{Result, SpotsError};
use crate::options::{Options, Rotation};
use crate::pool::{Candidate, Pool};

/// Screen pixels of height difference that count as one tile apart.
const HEIGHT_PER_TILE: f64 = 16.0;

#[derive(Debug)]
pub struct Pick {
    pub zoom: i32,
    pub candidate: Candidate,
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub rotation: i64,
    pub rank: f64,
    pub lead: Option<f64>,
    pub hold_score: f64,
    /// The spacing factor, the detail weight and the picks already made at its zoom, as ranked.
    pub spacing: f64,
    pub detail: f64,
    pub turn: usize,
}

/// A view already chosen, the overview included.
struct Chosen {
    at: [f64; 3],
    cell: i64,
    rotation: Option<u32>,
    overview: bool,
}

/// A candidate's standing in one round of picking.
#[derive(Clone, Copy)]
struct Ranked {
    rank: f64,
    zoom: i32,
    index: usize,
    spacing: f64,
    detail: f64,
    turn: usize,
}

impl Ranked {
    fn order(&self, other: &Ranked) -> std::cmp::Ordering {
        self.rank
            .total_cmp(&other.rank)
            .then(self.zoom.cmp(&other.zoom))
            .then(self.index.cmp(&other.index))
            .then(self.spacing.total_cmp(&other.spacing))
            .then(self.detail.total_cmp(&other.detail))
            .then(self.turn.cmp(&other.turn))
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs()).max((a[2] - b[2]).abs() / HEIGHT_PER_TILE)
}

/// Views closer than this (in tiles) from the same angle are the same view.
fn gap(cell: i64, other: i64, size: i64) -> f64 {
    (cell.max(other) as f64 / 2.0).min(size as f64 / 4.0)
}

struct Spacing<'a> {
    options: &'a Options,
    size: i64,
}

impl Spacing<'_> {
    /// A candidate's score after spacing, and whether it shows a spot already shown from another angle;
    /// `None` when it may not be shown.
    fn apply(&self, c: &Candidate, chosen: &[Chosen], picked: usize) -> Result<Option<(f64, bool)>> {
        let o = self.options;
        let mut factor = 1.0f64;
        let mut repeat = false;
        for other in chosen {
            let d = distance(c.aim, other.at);
            let reach = gap(c.cell, other.cell, self.size);
            let scale = if o.falloff_by_cell { c.cell.max(other.cell) } else { o.cell };
            if scale == 0 {
                return Err(SpotsError::BadOption("cell"));
            }
            let near = (d / scale as f64).min(1.0);
            if c.rotation == other.rotation {
                if d < reach && (!other.overview || c.cell >= self.size) {
                    return Ok(None);
                }
                factor = factor.min(near);
            } else {
                if d < reach && !other.overview && picked as i64 + 1 >= o.base_views {
                    return Ok(None); // another angle on a shown spot only fills up to base_views
                }
                repeat = repeat || d < reach;
                factor = factor.min(o.angle_repeat + (1.0 - o.angle_repeat) * near);
            }
        }
        Ok(Some((c.score * factor, repeat)))
    }
}

/// The close-ups chosen from the pool, in pick order, with their hold scores.
pub fn choose(pool: &Pool, options: &Options) -> Result<Vec<Pick>> {
    let mut levels = pool.levels.clone();
    let auto = options.auto();
    let saved = options.saved_rotation;
    let size = pool.size;
    let budget = {
        let built = pool.detailed.len() as f64;
        if options.budget_tiles == 0.0 {
            return Err(SpotsError::BadOption("budget_tiles"));
        }
        let grown = (options.base_views as f64 + (built / options.budget_tiles).log2()).round_ties_even() as i64;
        options.count.min(options.base_views.max(grown))
    };
    let spacing = Spacing { options, size };
    let mut chosen = vec![Chosen {
        at: [pool.bounds.cx, pool.bounds.cy, pool.bounds.zm as f64],
        cell: size,
        rotation: auto.then_some(saved),
        overview: true,
    }];
    let mut picks: Vec<(i32, Candidate, f64, Option<f64>, Ranked)> = Vec::new();

    while (picks.len() as i64) + 1 < budget {
        let used = |zoom: i32| picks.iter().filter(|p| p.0 == zoom).count();
        let mut ranked: Vec<Ranked> = Vec::new();
        for (&zoom, cells) in &levels {
            let turn = used(zoom);
            for (index, c) in cells.iter().enumerate() {
                let Some((score, repeat)) = spacing.apply(c, &chosen, picks.len())? else {
                    continue;
                };
                // another angle on a spot already shown must still be worth a view
                if score > 0.0 && (!repeat || score >= options.min_score) {
                    if size == 0 {
                        return Err(SpotsError::Degenerate("content box has no size"));
                    }
                    let detail = (options.detail_span * c.cell as f64 / size as f64).min(1.0).powi(2);
                    ranked.push(Ranked {
                        rank: score * detail / (1.0 + turn as f64),
                        zoom,
                        index,
                        spacing: score / c.score,
                        detail,
                        turn,
                    });
                }
            }
        }
        if ranked.is_empty() {
            break;
        }
        ranked.sort_by(|a, b| b.order(a));
        let mut winner = 0;
        if options.tie_margin != 0.0 {
            // near-ties go to the candidate with more of its weight in rides, track and paths
            let floor = ranked[0].rank / (1.0 + options.tie_margin);
            let active_of = |r: &Ranked| levels[&r.zoom][r.index].active;
            for (i, r) in ranked.iter().enumerate().take_while(|(_, r)| r.rank >= floor) {
                let better = (active_of(r), r.rank).partial_cmp(&(active_of(&ranked[winner]), ranked[winner].rank));
                if better == Some(std::cmp::Ordering::Greater) {
                    winner = i;
                }
            }
        }
        let top = ranked[winner];
        let runner_up = if winner == 0 { ranked.get(1) } else { ranked.first() };
        let lead = runner_up.filter(|r| r.rank != 0.0).map(|r| top.rank / r.rank);
        let c = levels.get_mut(&top.zoom).map(|cells| cells.remove(top.index)).ok_or(SpotsError::Degenerate("lost a level"))?;
        chosen.push(Chosen { at: c.aim, cell: c.cell, rotation: c.rotation, overview: false });
        picks.push((top.zoom, c, top.rank, lead, top));
    }

    // Hold scores: the pick's own score, plus the scores of spots culled for being near it.
    let mut holds: Vec<f64> = picks.iter().map(|p| p.1.score).collect();
    let mut culled: Vec<([u64; 3], i64, [f64; 3], f64)> = Vec::new();
    for c in levels.values().flatten() {
        let key = |s: &[f64; 3]| s.map(|v| (v + 0.0).to_bits());
        if picks.iter().any(|p| key(&p.1.spot) == key(&c.spot) && p.1.cell == c.cell) {
            continue;
        }
        match culled.iter_mut().find(|e| e.0 == key(&c.spot) && e.1 == c.cell) {
            Some(entry) => entry.3 = c.spot_score, // a repeated spot keeps its place, with the last score
            None => culled.push((key(&c.spot), c.cell, c.spot, c.spot_score)),
        }
    }
    for (_, cell, spot, score) in &culled {
        let nearest = picks
            .iter()
            .enumerate()
            .map(|(k, p)| (distance(*spot, p.1.aim), k, p.1.cell))
            .filter(|&(d, _, other)| d < gap(*cell, other, size))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((_, k, _)) = nearest {
            holds[k] += score / levels.len() as f64 / 2.0;
        }
    }

    Ok(picks
        .into_iter()
        .zip(holds)
        .enumerate()
        .map(|(n, ((zoom, candidate, rank, lead, ranked), hold_score))| {
            let rotation = match &options.rotation {
                Rotation::Auto => candidate.rotation.map_or(0, i64::from),
                Rotation::Keep => i64::from(saved),
                Rotation::Cycle => (i64::from(saved) + n as i64 + 1).rem_euclid(4),
                Rotation::Fixed(r) => r.rem_euclid(4),
            };
            Pick {
                zoom,
                x: candidate.aim[0].round_ties_even() as i64,
                y: candidate.aim[1].round_ties_even() as i64,
                z: candidate.aim[2].round_ties_even() as i64,
                candidate,
                rotation,
                rank,
                lead,
                hold_score,
                spacing: ranked.spacing,
                detail: ranked.detail,
                turn: ranked.turn,
            }
        })
        .collect())
}
