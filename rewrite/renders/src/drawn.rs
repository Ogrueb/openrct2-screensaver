//! A view as the drawing page sends it, checked and reduced to what the views file keeps.

use serde::Serialize;
use serde_json::Value;

use crate::text::{float_of, int_of, py_max, py_min, round_to};
use crate::{Error, Result};

/// A drawn view; the fields follow the order the views file writes them in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DrawnView {
    pub x: f64,
    pub y: f64,
    pub z: i64,
    pub rotation: i64,
    pub zoom: i64,
    pub hold: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<bool>,
    #[serde(rename = "holdSet", skip_serializing_if = "Option::is_none")]
    pub hold_set: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    #[serde(rename = "panChanges", skip_serializing_if = "Option::is_none")]
    pub pan_changes: Option<String>,
}

impl DrawnView {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

fn member<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.as_object()
        .ok_or_else(|| Error::value("a view is a table"))?
        .get(key)
        .ok_or_else(|| Error::value(format!("'{key}'")))
}

fn flag(v: &Value, key: &str) -> Option<bool> {
    v.get(key).filter(|f| parkdata::pyval::truthy(f)).map(|_| true)
}

/// Checks a view the page sent and reduces it to what the views file keeps.
pub fn clean_view(v: &Value) -> Result<DrawnView> {
    let x = round_to(float_of(member(v, "x")?)?, 2);
    let y = round_to(float_of(member(v, "y")?)?, 2);
    let z = int_of(member(v, "z")?)?;
    let rotation = int_of(member(v, "rotation")?)?.rem_euclid(4);
    let zoom = int_of(member(v, "zoom")?)?.clamp(-2, 3);
    let hold = py_max(1.0, py_min(600.0, round_to(float_of(member(v, "hold")?)?, 1)));
    if !((-1001.0..2002.0).contains(&x) && (-1001.0..2002.0).contains(&y)) {
        return Err(Error::value(format!(
            "view ({}, {}) is outside the map",
            pipeline::text::percent_g(x),
            pipeline::text::percent_g(y)
        )));
    }
    let pan = match v.get("pan") {
        Some(p) if parkdata::pyval::truthy(p) => float_of(p)?,
        _ => 0.0,
    };
    let pan = py_max(0.0, py_min(1.0, round_to(pan, 2)));
    let pan_changes = match v.get("panChanges").and_then(Value::as_str) {
        Some(c @ ("start" | "end")) => Some(c.to_owned()),
        _ => None,
    };
    Ok(DrawnView {
        x,
        y,
        z,
        rotation,
        zoom,
        hold,
        manual: flag(v, "manual"),
        overview: flag(v, "overview"),
        hold_set: flag(v, "holdSet"),
        pan: (pan > 0.0).then_some(pan),
        pan_changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cleans_a_drawn_view() {
        let v = clean_view(&json!({"x": 60, "y": 55, "z": 80, "zoom": 0, "rotation": 5, "hold": 9.04, "manual": true, "pan": 0.333})).unwrap();
        assert_eq!((v.rotation, v.hold, v.pan), (1, 9.0, Some(0.33)));
        assert!(clean_view(&json!({"x": 5000, "y": 1, "z": 0, "zoom": 0, "rotation": 0, "hold": 5})).is_err());
    }
}
