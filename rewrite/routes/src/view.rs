//! A generated view: the members the stages read are typed, everything else a stage passes along stays in `extra`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Result, RouteError};
use crate::geometry::Eye;

pub type Table = Map<String, Value>;

/// A tile coordinate as JSON: a whole number reads as an integer, as generated views' positions do (only views
/// from the editor keep a fraction).
pub fn coordinate_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9e15 {
        Value::from(v as i64)
    } else {
        Value::from(v)
    }
}

fn coordinate<S: serde::Serializer>(v: &f64, s: S) -> std::result::Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&coordinate_value(*v), s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    #[serde(serialize_with = "coordinate")]
    pub x: f64,
    #[serde(serialize_with = "coordinate")]
    pub y: f64,
    pub z: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bead: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ride: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ride_end: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Table>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<Table>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Table>,
    #[serde(default, rename = "panChanges", skip_serializing_if = "Option::is_none")]
    pub pan_changes: Option<String>,
    #[serde(default, rename = "zoomThreshold", skip_serializing_if = "Option::is_none")]
    pub zoom_threshold: Option<f64>,
    #[serde(default, rename = "showAt", skip_serializing_if = "Option::is_none")]
    pub show_at: Option<i64>,
    #[serde(flatten)]
    pub extra: Table,
}

/// Python truthiness of a JSON value.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

impl View {
    /// The whole tile the view stands on.
    pub fn tile(&self) -> (i64, i64) {
        (self.x as i64, self.y as i64)
    }

    pub fn from_json(v: &Value) -> Result<View> {
        View::deserialize(v).map_err(|e| RouteError::value(format!("view: {e}")))
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn zoom_level(&self) -> Result<i64> {
        self.zoom.ok_or(RouteError::Missing("zoom"))
    }

    pub fn hold_time(&self) -> Result<f64> {
        self.hold.ok_or(RouteError::Missing("hold"))
    }

    pub fn rotation(&self) -> Result<i64> {
        self.rotation.ok_or(RouteError::Missing("rotation"))
    }

    pub fn is_overview(&self) -> bool {
        self.overview == Some(true)
    }

    pub fn is_fixed(&self) -> bool {
        self.fixed == Some(true)
    }

    pub fn is_bead(&self) -> bool {
        self.bead == Some(true)
    }

    /// `v.get("show")` is truthy: the view plays a show.
    pub fn has_show(&self) -> bool {
        self.show.as_ref().is_some_and(|s| !s.is_empty())
    }

    /// `v.get("cue")` is truthy.
    pub fn has_cue(&self) -> bool {
        self.cue.as_ref().is_some_and(|c| !c.is_empty())
    }

    /// The `_district` the picker left, if any.
    pub fn district(&self) -> Option<i64> {
        self.extra.get("_district").and_then(Value::as_i64)
    }

    /// The pan share, 0 when the view has none.
    pub fn pan_share(&self) -> f64 {
        self.pan.unwrap_or(0.0)
    }

    /// Where the camera sits, for the screen geometry.
    pub fn eye(&self) -> Result<Eye> {
        Ok(Eye { x: self.x, y: self.y, z: self.z as f64, rotation: self.rotation()? })
    }

    /// The `why` table, made when absent.
    pub fn why_mut(&mut self) -> &mut Table {
        self.why.get_or_insert_with(Table::new)
    }

    /// A close-up that is not a companion view: what the route is made of.
    pub fn is_close(&self) -> bool {
        !self.is_overview() && self.animation.is_none() && self.show.is_none()
    }
}

impl View {
    /// Whether the view cuts in on the park's clock (a cue with `tick` and `cut`).
    pub fn is_cut(&self) -> bool {
        self.cue.as_ref().is_some_and(|cue| cue.get("cut").is_some_and(truthy) && cue.contains_key("tick"))
    }

    /// Whether the view plays in the park's route: everything but shows and the companion animation
    /// views placed after the others.
    pub fn in_route(&self) -> bool {
        self.show.is_none() && (self.animation.is_none() || self.is_fixed())
    }
}
