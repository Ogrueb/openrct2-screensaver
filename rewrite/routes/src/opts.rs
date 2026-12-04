//! The view options the route stages read (`VIEW_DEFAULTS` merged over the playlist's).

use serde::{Deserialize, Deserializer};

use crate::error::{Result, RouteError};
use crate::num::modulo;

fn whole<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<i64, D::Error> {
    Ok(f64::deserialize(d)? as i64)
}

fn whole_pair<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<[i64; 2], D::Error> {
    let items = Vec::<f64>::deserialize(d)?;
    match items.as_slice() {
        [w, h] => Ok([*w as i64, *h as i64]),
        _ => Err(serde::de::Error::custom("screen needs two numbers")),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Opts {
    #[serde(deserialize_with = "whole_pair")]
    pub screen: [i64; 2],
    pub fill_window: f64,
    pub fill_land: f64,
    #[serde(deserialize_with = "whole")]
    pub path_samples: i64,
    pub nudge: f64,
    pub nudge_keep: f64,
    pub beads: bool,
    pub bead_seconds: f64,
    pub bead_band: f64,
    pub bead_still: f64,
    pub bead_pan: f64,
    pub route_speed: f64,
    pub route_change: f64,
    pub route_district: f64,
    pub zoom_threshold: f64,
    pub pan_tolerance: f64,
    pub pan_tolerance_step: f64,
    pub pan: f64,
    pub pan_timing: bool,
    pub move_min: f64,
    pub park_cap: f64,
    pub park_min: f64,
    pub park_time: f64,
    pub time_scale: f64,
    pub view_time: f64,
    #[serde(deserialize_with = "whole")]
    pub base_views: i64,
    #[serde(deserialize_with = "whole")]
    pub count: i64,
    #[serde(deserialize_with = "whole")]
    pub circuit_variants: i64,
    pub variant_margin: f64,
    pub circuit_reverse: bool,
    #[serde(deserialize_with = "whole")]
    pub ride_pans: i64,
    #[serde(deserialize_with = "whole")]
    pub ride_tiles: i64,
    pub ride_run: f64,
    pub ride_band: f64,
    pub ride_detour: f64,
    pub ride_fill: f64,
    pub ride_visible: f64,
    pub ride_float: f64,
    pub ride_floating: f64,
    pub ride_heading: f64,
    #[serde(deserialize_with = "whole")]
    pub ride_zoom: i64,
    pub ride_status: String,
    pub ride_edge: f64,
    pub ride_void: f64,
    #[serde(deserialize_with = "whole")]
    pub ride_tries: i64,
    pub ride_overshoot: f64,
    pub angle_weights: Vec<f64>,
    #[serde(default, deserialize_with = "whole")]
    pub saved_rotation: i64,
}

impl Opts {
    pub fn from_json(v: &serde_json::Value) -> Result<Opts> {
        Opts::deserialize(v).map_err(|e| RouteError::value(format!("options: {e}")))
    }

    /// The window the frame fills are measured over: `screen` times `fill_window`.
    pub fn fill_screen(&self) -> [f64; 2] {
        self.screen.map(|n| (n as f64 * self.fill_window).round_ties_even())
    }

    /// Score factor of a view from angle `r`, counted from the saved angle.
    pub fn angle_weight(&self, r: i64) -> Result<f64> {
        let weights: &[f64; 4] = self
            .angle_weights
            .as_slice()
            .try_into()
            .map_err(|_| RouteError::value("angle_weights needs four values"))?;
        Ok(weights[modulo(r - self.saved_rotation, 4) as usize])
    }

    /// The fastest legible pan at a zoom level, screen px/s.
    pub fn tolerance(&self, zoom: i64) -> f64 {
        let step = self.pan_tolerance_step;
        step.max(self.pan_tolerance - step * (zoom + 2) as f64)
    }

    /// The tolerance a pan between views runs at: the fixed threshold when set, else the zoom's.
    pub fn threshold_or_tolerance(&self, zoom: i64) -> f64 {
        if self.zoom_threshold != 0.0 {
            self.zoom_threshold
        } else {
            self.tolerance(zoom)
        }
    }
}
