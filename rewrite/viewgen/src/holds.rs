//! How long each view holds.

use spots::exact::ExactSum;

use crate::error::{Result, ViewError};
use crate::options::HoldOptions;
use crate::pyround::round_to;

/// Hold times for an overview plus close-ups, written into `holds` (one slot per view, the overview first):
/// `park_time` for up to `base_views` views and `view_time` per view beyond; every view gets at least
/// `view_time`, the rest goes to the close-ups by score, and the overview holds `overview_lead` longer than any
/// close-up. Returns the park's total.
pub fn spot_holds(holds: &mut [Option<f64>], scores: &[f64], o: &HoldOptions) -> Result<f64> {
    let n = holds.len();
    let extra = (n as i64 - o.base_views).max(0) as f64;
    let minimum = o.view_time;
    let total = (o.park_time + extra * minimum).max(n as f64 * minimum);
    if n == 1 {
        holds[0] = Some(total);
        return Ok(total);
    }
    let overview = minimum + extra * o.overview_time;
    let rest = (total - overview - (n as f64 - 1.0) * minimum).max(0.0);
    let weight = match scores.iter().copied().exact_sum() {
        0.0 => 1.0,
        w => w,
    };
    let top = scores.iter().copied().reduce(f64::max).ok_or(ViewError::Degenerate("no scores"))? / weight;
    let room = (total - n as f64 * minimum - o.overview_lead) / (1.0 + top);
    if !room.is_finite() {
        return Err(ViewError::Degenerate("division by zero"));
    }
    let rest = rest.min(room).max(0.0);
    let first = holds.first_mut().ok_or(ViewError::Degenerate("no views"))?;
    *first = Some(round_to(total - (n as f64 - 1.0) * minimum - rest, 1));
    for (slot, score) in holds[1..].iter_mut().zip(scores) {
        *slot = Some(round_to(minimum + rest * score / weight, 1));
    }
    let held: Option<Vec<f64>> = holds.iter().copied().collect();
    Ok(round_to(held.ok_or(ViewError::Degenerate("a view has no hold"))?.into_iter().exact_sum(), 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> HoldOptions {
        HoldOptions { base_views: 4, view_time: 5.0, park_time: 30.0, overview_time: 1.0, overview_lead: 2.0 }
    }

    #[test]
    fn a_lone_overview_holds_the_park_time() {
        let mut holds = [None];
        assert_eq!(spot_holds(&mut holds, &[], &options()).unwrap(), 30.0);
        assert_eq!(holds[0], Some(30.0));
    }

    #[test]
    fn the_overview_outlasts_every_close_up() {
        let mut holds = [None; 4];
        let total = spot_holds(&mut holds, &[3.0, 2.0, 1.0], &options()).unwrap();
        let held: Vec<f64> = holds.iter().flatten().copied().collect();
        assert!(held[0] >= held[1] + 2.0 - 0.1);
        assert!((total - 30.0).abs() < 0.2);
    }

    #[test]
    fn views_without_scores_are_an_error() {
        assert!(spot_holds(&mut [None, None], &[], &options()).is_err());
    }
}
