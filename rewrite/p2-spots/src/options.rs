//! The view options the scoring stage reads, taken from the request's JSON.

use serde_json::Value;

use crate::error::{Result, SpotsError};

#[derive(Clone, Debug, PartialEq)]
pub enum TrackActivity {
    /// Every track element is active.
    All,
    /// Track of rides without a moving vehicle counts as static, completely.
    Moving,
    /// ... keeping this share of its active weight.
    Share(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rotation {
    Auto,
    Keep,
    Cycle,
    Fixed(i64),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub count: i64,
    pub cell: i64,
    pub zoom_min: i64,
    pub zoom_max: i64,
    pub base_views: i64,
    pub budget_tiles: f64,
    pub min_score: f64,
    pub count_cap: f64,
    pub layer_gap: f64,
    pub detail_span: f64,
    pub activity: f64,
    pub fixed_grid: bool,
    pub tie_margin: f64,
    pub wide_limit: f64,
    pub track_activity: TrackActivity,
    pub large_scenery_once: bool,
    pub aim_visible: bool,
    pub screen: [i64; 2],
    pub fill_window: f64,
    pub fill_land: f64,
    pub cover_share: f64,
    pub floor_share: f64,
    pub water_depth: i64,
    pub fill_min: f64,
    pub fill_power: f64,
    pub hide_own: bool,
    pub hide_weighted: bool,
    pub falloff_by_cell: bool,
    pub angle_repeat: f64,
    pub rotation: Rotation,
    pub angle_weights: Vec<f64>,
    pub saved_rotation: u32,
    /// Diagnostic scaling of every spot's score (tools/viewstability): the largest change as a share, and its seed.
    pub jitter: f64,
    pub jitter_seed: String,
}

/// A JSON number, or a string holding one.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok().filter(|v: &f64| v.is_finite()),
        _ => None,
    }
}

/// Whole-number reading of an option, truncating like an integer conversion.
fn whole(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.abs() < 9e18).map(|f| f.trunc() as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A seed as Python's `%s` writes it.
fn seed_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

struct Source<'a>(&'a Value);

impl Source<'_> {
    fn raw(&self, key: &'static str) -> Result<&Value> {
        self.0.get(key).ok_or(SpotsError::BadOption(key))
    }

    fn float(&self, key: &'static str) -> Result<f64> {
        number(self.raw(key)?).ok_or(SpotsError::BadOption(key))
    }

    fn int(&self, key: &'static str) -> Result<i64> {
        whole(self.raw(key)?).ok_or(SpotsError::BadOption(key))
    }

    fn flag(&self, key: &'static str) -> Result<bool> {
        match self.raw(key)? {
            Value::Bool(b) => Ok(*b),
            other => number(other).map(|n| n != 0.0).ok_or(SpotsError::BadOption(key)),
        }
    }

    fn is(&self, key: &'static str, word: &str) -> Result<bool> {
        Ok(self.raw(key)?.as_str() == Some(word))
    }
}

impl Options {
    pub fn from_json(request: &Value, saved_rotation: u32) -> Result<Options> {
        let src = Source(request);
        let screen = match src.raw("screen")? {
            Value::Array(items) => match items.as_slice() {
                [w, h] => [whole(w).ok_or(SpotsError::BadOption("screen"))?, whole(h).ok_or(SpotsError::BadOption("screen"))?],
                _ => return Err(SpotsError::BadOption("screen")),
            },
            _ => return Err(SpotsError::BadOption("screen")),
        };
        let rotation = match src.raw("rotation")? {
            Value::String(s) if s == "auto" => Rotation::Auto,
            Value::String(s) if s == "keep" => Rotation::Keep,
            Value::String(s) if s == "cycle" => Rotation::Cycle,
            other => Rotation::Fixed(whole(other).ok_or(SpotsError::BadOption("rotation"))?),
        };
        let track_activity = match src.raw("track_activity")? {
            Value::String(s) if s == "all" => TrackActivity::All,
            Value::String(s) if s == "moving" => TrackActivity::Moving,
            other => TrackActivity::Share(number(other).ok_or(SpotsError::BadOption("track_activity"))?),
        };
        let angle_weights = match src.raw("angle_weights")? {
            Value::Array(items) => {
                items.iter().map(|v| number(v).ok_or(SpotsError::BadOption("angle_weights"))).collect::<Result<_>>()?
            }
            _ => return Err(SpotsError::BadOption("angle_weights")),
        };
        Ok(Options {
            count: src.int("count")?,
            cell: src.int("cell")?,
            zoom_min: src.int("zoom_min")?,
            zoom_max: src.int("zoom_max")?,
            base_views: src.int("base_views")?,
            budget_tiles: src.float("budget_tiles")?,
            min_score: src.float("min_score")?,
            count_cap: src.float("count_cap")?,
            layer_gap: src.float("layer_gap")?,
            detail_span: src.float("detail_span")?,
            activity: src.float("activity")?,
            fixed_grid: src.is("grid_anchor", "map")?,
            tie_margin: src.float("tie_margin")?,
            wide_limit: src.float("wide_limit")?,
            track_activity,
            large_scenery_once: src.is("large_scenery", "object")?,
            aim_visible: src.is("aim", "visible")?,
            screen,
            fill_window: src.float("fill_window")?,
            fill_land: src.float("fill_land")?,
            cover_share: src.float("cover_share")?,
            floor_share: src.float("floor_share")?,
            water_depth: src.int("water_depth")?,
            fill_min: src.float("fill_min")?,
            fill_power: src.float("fill_power")?,
            hide_own: src.flag("hide_own")?,
            hide_weighted: src.flag("hide_weighted")?,
            falloff_by_cell: src.is("falloff", "cell")?,
            angle_repeat: src.float("angle_repeat")?,
            rotation,
            angle_weights,
            saved_rotation,
            jitter: request.get("jitter").map_or(Ok(0.0), |v| number(v).ok_or(SpotsError::BadOption("jitter")))?,
            jitter_seed: request.get("jitter_seed").map_or_else(|| "0".to_owned(), seed_text),
        })
    }

    /// Score factor of a view from angle `r`, the weights counted from the saved angle.
    pub fn angle_bias(&self, r: u32) -> Result<f64> {
        let weights: &[f64; 4] =
            self.angle_weights.as_slice().try_into().map_err(|_| SpotsError::BadOption("angle_weights"))?;
        let turn = (i64::from(r) - i64::from(self.saved_rotation)).rem_euclid(4);
        Ok(weights[turn as usize])
    }

    pub fn auto(&self) -> bool {
        self.rotation == Rotation::Auto
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn request() -> Value {
        json!({"count": 8, "cell": 32, "zoom_min": -2, "zoom_max": 1, "base_views": 4, "budget_tiles": 256,
            "min_score": 0.25, "count_cap": 0.9, "layer_gap": 0.5, "detail_span": 5, "activity": 0.5,
            "grid_anchor": "content", "tie_margin": 0, "wide_limit": 0.5, "track_activity": "moving",
            "large_scenery": "tile", "aim": "spot", "screen": [1920, 1080], "fill_window": 2.0, "fill_land": 0.3,
            "cover_share": 0.3, "floor_share": 0.5, "water_depth": 24, "fill_min": 0.5, "fill_power": 2.0,
            "hide_own": false, "hide_weighted": false, "falloff": "fixed", "angle_repeat": 0.5, "rotation": 2,
            "angle_weights": [1, 0, 0.5, 1]})
    }

    #[test]
    fn reads_every_option() {
        let o = Options::from_json(&request(), 1).unwrap();
        assert_eq!(o.rotation, Rotation::Fixed(2));
        assert_eq!(o.track_activity, TrackActivity::Moving);
        // counted from the saved angle: angle 1 is the first weight
        assert_eq!(o.angle_bias(1).unwrap(), 1.0);
        assert_eq!(o.angle_bias(2).unwrap(), 0.0);
        assert_eq!(o.angle_bias(0).unwrap(), 1.0);
    }

    #[test]
    fn missing_or_malformed_options_are_errors() {
        assert!(Options::from_json(&json!({}), 0).is_err());
        let mut bad = request();
        bad["angle_weights"] = json!([1, 2, 3]);
        let o = Options::from_json(&bad, 0).unwrap();
        assert!(o.angle_bias(0).is_err());
    }
}
