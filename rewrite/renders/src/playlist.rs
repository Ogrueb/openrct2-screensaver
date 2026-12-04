//! A built playlist's parks as the contact sheet reads them.

use routes::View;
use serde_json::{Map, Value};

use crate::text::float_of;
use crate::{Error, Result};

/// One park of a `.playlist.json`.
#[derive(Debug, Clone)]
pub struct PlaylistPark {
    pub key: Option<String>,
    pub name: Option<String>,
    pub file_name: String,
    pub views: Vec<View>,
    /// The views as written, for the places that print a value as the file holds it.
    pub raw_views: Vec<Map<String, Value>>,
    pub variants: usize,
    pub hand_set: bool,
    /// `parkTime`, when the file has a non-zero one.
    pub park_time: Option<f64>,
}

fn truthy_text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

impl PlaylistPark {
    pub fn from_json(v: &Value) -> Result<PlaylistPark> {
        let table = v.as_object().ok_or_else(|| Error::value("a park is a table"))?;
        let file_name = table
            .get("fileName")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::value("'fileName'"))?
            .to_owned();
        let raw = match table.get("views") {
            Some(Value::Array(items)) => items.as_slice(),
            Some(_) => return Err(Error::value("views is not a list")),
            None => return Err(Error::value("'views'")),
        };
        let mut views = Vec::with_capacity(raw.len());
        let mut raw_views = Vec::with_capacity(raw.len());
        for item in raw {
            views.push(View::from_json(item)?);
            raw_views.push(item.as_object().cloned().unwrap_or_default());
        }
        let park_time = match table.get("parkTime") {
            Some(t) if parkdata::pyval::truthy(t) => Some(float_of(t)?),
            _ => None,
        };
        Ok(PlaylistPark {
            key: truthy_text(table.get("key")),
            name: truthy_text(table.get("name")),
            file_name,
            views,
            raw_views,
            variants: table.get("variants").and_then(Value::as_array).map_or(0, Vec::len),
            hand_set: table.get("handSet").is_some_and(parkdata::pyval::truthy),
            park_time,
        })
    }

    /// The name shown for the park: its name, else its file.
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.file_name)
    }
}

/// A view's field as the file holds it, printed as Python's `%s` would.
pub fn raw_text(view: &Map<String, Value>, key: &str, default: &str) -> String {
    view.get(key).map_or_else(|| default.to_owned(), pipeline::text::python_str)
}
