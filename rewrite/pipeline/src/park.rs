//! A park resolved for a playlist: its file, name, views, pans and the settings the editor shows.

use parkdata::companions::Companion;
use routes::circuit::RouteMetrics;
use routes::pans::PanSpeed;
use routes::View;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An alternative circuit order of a park's generated views.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Variant {
    pub views: Vec<View>,
    #[serde(rename = "parkTime")]
    pub park_time: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reverse: bool,
}

/// A park as `resolve_park` leaves it, for the script, the playlist and the scores file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Park {
    pub key: String,
    pub name: String,
    pub author: Option<String>,
    pub member: String,
    /// The park file's bytes, copied into the sequence folder.
    #[serde(skip)]
    pub data: Vec<u8>,
    #[serde(rename = "savedRotation")]
    pub saved_rotation: i64,
    /// The stem of the profile the park matched.
    pub profile: Option<String>,
    pub warnings: Vec<String>,
    /// Pans given more time, and the seconds added.
    pub stretched: (usize, f64),
    /// Pans over the bead band, and beads placed.
    pub beads: (usize, usize),
    pub nudged: usize,
    pub timing: Option<Value>,
    pub rides: usize,
    pub variants: Vec<Variant>,
    #[serde(rename = "panTolerance")]
    pub pan_tolerance: [f64; 2],
    #[serde(rename = "returnPan")]
    pub return_pan: bool,
    pub pans: Vec<PanSpeed>,
    pub route: Option<RouteMetrics>,
    pub animations: Vec<Value>,
    #[serde(rename = "savedName")]
    pub saved_name: String,
    #[serde(rename = "mapSize")]
    pub map_size: (i64, i64),
    #[serde(rename = "hasStorage")]
    pub has_storage: bool,
    pub settings: Value,
    #[serde(with = "companion_pairs")]
    pub companions: Vec<Companion>,
    #[serde(rename = "companionCamera")]
    pub companion_camera: bool,
    #[serde(rename = "companionSettings")]
    pub companion_settings: Value,
    #[serde(rename = "fileName")]
    pub file_name: String,
    pub views: Vec<View>,
    #[serde(rename = "defaultViews")]
    pub default_views: Option<Vec<View>>,
    pub source: String,
    #[serde(rename = "viewScreen")]
    pub view_screen: Option<Value>,
    pub bounds: Option<Value>,
    #[serde(rename = "box")]
    pub content_box: Option<Value>,
    #[serde(rename = "viewCount")]
    pub view_count: i64,
    #[serde(rename = "parkTime")]
    pub park_time: Option<f64>,
    /// The index of the park's LOAD command, set when the script is written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load: Option<i64>,
}

impl Default for Park {
    fn default() -> Park {
        Park {
            key: String::new(),
            name: String::new(),
            author: None,
            member: String::new(),
            data: Vec::new(),
            saved_rotation: 0,
            profile: None,
            warnings: Vec::new(),
            stretched: (0, 0.0),
            beads: (0, 0),
            nudged: 0,
            timing: None,
            rides: 0,
            variants: Vec::new(),
            pan_tolerance: [0.0, 0.0],
            return_pan: true,
            pans: Vec::new(),
            route: None,
            animations: Vec::new(),
            saved_name: String::new(),
            map_size: (0, 0),
            has_storage: false,
            settings: Value::Null,
            companions: Vec::new(),
            companion_camera: false,
            companion_settings: Value::Null,
            file_name: String::new(),
            views: Vec::new(),
            default_views: None,
            source: String::new(),
            view_screen: None,
            bounds: None,
            content_box: None,
            view_count: 0,
            park_time: None,
            load: None,
        }
    }
}

/// Companions as `[label, code]` pairs.
mod companion_pairs {
    use parkdata::companions::Companion;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(list: &[Companion], s: S) -> Result<S::Ok, S::Error> {
        list.iter().map(|c| (&c.label, &c.code)).collect::<Vec<_>>().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Companion>, D::Error> {
        let pairs = Vec::<(String, String)>::deserialize(d)?;
        Ok(pairs.into_iter().map(|(label, code)| Companion { label, code }).collect())
    }
}
