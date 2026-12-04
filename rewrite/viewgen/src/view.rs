//! The views the generator hands on: a position, a zoom and an angle, with the reasons for them.

use serde::{Deserialize, Deserializer, Serialize};

/// A close-up's spot in the pool: its zoom, anchor and cell.
pub type SpotKey = (i32, [f64; 3], i64);

fn double_option<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::<i64>::deserialize(d).map(Some)
}

/// One view of a park: the overview first, then close-ups, then tower views.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct View {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub zoom: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// The close-up's candidates in the pool.
    #[serde(default, rename = "_spot", skip_serializing_if = "Option::is_none")]
    pub spot: Option<SpotKey>,
    /// The district a view belongs to; `Some(None)` for a tower view with no close-up near it.
    #[serde(default, rename = "_district", deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub district: Option<Option<i64>>,
    #[serde(default, rename = "_home", skip_serializing_if = "Option::is_none")]
    pub home: Option<(i64, i32)>,
    #[serde(default, rename = "_tower", skip_serializing_if = "Option::is_none")]
    pub tower: Option<bool>,
}

impl View {
    pub fn is_close(&self) -> bool {
        self.spot.is_some()
    }
}

/// Why a view is where it is.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Why {
    Pick(PickWhy),
    Tower(TowerWhy),
    Overview(OverviewWhy),
}

/// The factors of a close-up's rank, then what the district stage decided.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PickWhy {
    pub spot: f64,
    pub seen: f64,
    pub fill: f64,
    pub active: f64,
    pub spacing: f64,
    pub detail: f64,
    #[serde(rename = "zoomTurn")]
    pub zoom_turn: usize,
    pub rank: f64,
    pub lead: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<(i64, i32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TowerWhy {
    pub tower: i64,
    pub tiles: i64,
    pub zoom: i32,
    pub near: Option<i64>,
    pub fill: Option<[f64; 4]>,
}

/// What the overview records for the scores file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OverviewWhy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub districts: Option<DistrictSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub towers: Option<Vec<TowerReport>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DistrictSummary {
    pub districts: usize,
    pub points: usize,
    /// Per district (its number as text): home angle and zoom.
    pub homes: serde_json::Map<String, serde_json::Value>,
    pub changed: usize,
    pub merged: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TowerReport {
    pub x: i64,
    pub y: i64,
    pub height: i64,
    pub zoom: i32,
    pub fit: i32,
    #[serde(default, rename = "shownBy", skip_serializing_if = "Option::is_none")]
    pub shown_by: Option<[i64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fills: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<i64>,
}

impl View {
    /// The `why` of a close-up, when it has one of that kind.
    pub fn pick_why_mut(&mut self) -> Option<&mut PickWhy> {
        match &mut self.why {
            Some(Why::Pick(p)) => Some(p),
            _ => None,
        }
    }

    /// The overview's `why`, made when absent.
    pub fn overview_why_mut(&mut self) -> &mut OverviewWhy {
        if !matches!(self.why, Some(Why::Overview(_))) {
            self.why = Some(Why::Overview(OverviewWhy::default()));
        }
        match &mut self.why {
            Some(Why::Overview(o)) => o,
            _ => unreachable!("set just above"),
        }
    }
}
