//! The generator's view list: an overview, the picked close-ups, their holds, districts and tower views.

use spots::picks::{self, Pick};
use spots::pool::{self, Pool};
use spots::scene::Map;

use crate::district_views::district_views;
use crate::error::{Result, ViewError};
use crate::holds::spot_holds;
use crate::options::ViewOptions;
use crate::pyround::round_to;
use crate::tower_views::tower_views;
use crate::view::{PickWhy, View, Why};

/// The views of a park with the pool they were picked from.
#[derive(Debug)]
pub struct Generated {
    pub views: Vec<View>,
    pub pool: Pool,
}

/// The overview of the pool: the whole content box from the saved angle.
pub fn overview_view(pool: &Pool) -> View {
    View { x: pool.overview.x, y: pool.overview.y, z: pool.overview.z, zoom: pool.overview.zoom, overview: Some(true), ..View::default() }
}

/// A picked close-up with the factors of its rank, rounded as the scores file shows them.
pub fn close_view(pick: &Pick) -> View {
    let c = &pick.candidate;
    let why = PickWhy {
        spot: round_to(c.spot_score, 3),
        seen: round_to(c.seen, 3),
        fill: round_to(c.fill, 3),
        active: round_to(c.active, 3),
        spacing: round_to(pick.spacing, 3),
        detail: round_to(pick.detail, 3),
        zoom_turn: pick.turn,
        rank: round_to(pick.rank, 3),
        lead: pick.lead.map(|l| round_to(l, 3)),
        district: None,
        home: None,
        repeat: None,
        kept: None,
    };
    View {
        x: pick.x,
        y: pick.y,
        z: pick.z,
        zoom: pick.zoom,
        rotation: Some(pick.rotation),
        why: Some(Why::Pick(why)),
        spot: Some((pick.zoom, c.spot, c.cell)),
        ..View::default()
    }
}

fn set_holds(views: &mut [View], scores: &[f64], opts: &ViewOptions) -> Result<f64> {
    let mut holds: Vec<Option<f64>> = views.iter().map(|v| v.hold).collect();
    let total = spot_holds(&mut holds, scores, &opts.holds);
    for (view, hold) in views.iter_mut().zip(holds) {
        view.hold = hold;
    }
    total
}

/// Sets the holds of views from a list of scores, as `spot_holds` does. Returns the park's total.
pub fn hold_views(views: &mut [View], scores: &[f64], opts: &ViewOptions) -> Result<f64> {
    set_holds(views, scores, opts)
}

/// An overview of the whole park, then close-ups of its busiest spots, by one rule for every park size.
/// `None` for a park with no content.
pub fn spot_views(map: &Map, opts: &ViewOptions, pool: Option<Pool>) -> Result<Option<Generated>> {
    let pool = match pool {
        Some(p) => p,
        None => match pool::build(map, &opts.spots)? {
            Some(p) => p,
            None => return Ok(None),
        },
    };
    let picked = picks::choose(&pool, &opts.spots)?;
    let mut views = vec![overview_view(&pool)];
    views.extend(picked.iter().map(close_view));
    let scores: Vec<f64> = picked.iter().map(|p| p.hold_score).collect();
    set_holds(&mut views, &scores, opts)?;
    let auto = opts.spots.auto();
    if opts.districts && auto {
        if let Some(summary) = district_views(&mut views, &pool, map, opts)? {
            views[0].overview_why_mut().districts = Some(summary);
        }
    }
    if auto && opts.towers.limit != 0 {
        // after the districts, so a tower takes its neighbour's final angle
        let held: Option<Vec<f64>> = views[1..].iter().map(|v| v.hold).collect();
        let mut hold_scores = held.ok_or(ViewError::Degenerate("a view has no hold"))?;
        if tower_views(&mut views, &mut hold_scores, map, pool.rasters.as_ref(), opts)? == Some(true) {
            set_holds(&mut views, &hold_scores, opts)?;
        }
    }
    Ok(Some(Generated { views, pool }))
}
