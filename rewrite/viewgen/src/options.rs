//! The view options the later stages read, typed from the playlist's merged `[views]` table.

use serde_json::Value;

use crate::error::{Result, ViewError};

/// A JSON number, or a string holding one.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok().filter(|v: &f64| v.is_finite()),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// An integer reading that truncates, like `int()`.
fn whole(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.abs() < 9e18).map(|f| f.trunc() as i64)),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// Reads options by name, falling back to a table of defaults where the Python merges one in.
struct Table<'a> {
    values: &'a Value,
    defaults: &'a [(&'static str, f64)],
}

impl Table<'_> {
    fn raw(&self, key: &'static str) -> Result<Value> {
        match self.values.get(key) {
            Some(v) => Ok(v.clone()),
            None => self
                .defaults
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| Value::from(*v))
                .ok_or(ViewError::BadOption(key)),
        }
    }

    fn float(&self, key: &'static str) -> Result<f64> {
        number(&self.raw(key)?).ok_or(ViewError::BadOption(key))
    }

    fn int(&self, key: &'static str) -> Result<i64> {
        whole(&self.raw(key)?).ok_or(ViewError::BadOption(key))
    }

    fn flag(&self, key: &'static str) -> Result<bool> {
        Ok(number(&self.raw(key)?).ok_or(ViewError::BadOption(key))? != 0.0)
    }
}

/// The district detection's own options (`districts.DEFAULTS`).
#[derive(Clone, Debug)]
pub struct DistrictOptions {
    pub points: i64,
    pub water_depth: i64,
    pub smooth: f64,
    pub persist: f64,
    pub cliff: i64,
    pub min: i64,
    pub max: f64,
    pub tower_height: i64,
    pub tower_rise: i64,
    pub tower_gap: i64,
    pub tower_ring: f64,
    pub tower_crown: i64,
    pub tower_share: f64,
    pub tower_merge: i64,
}

/// `districts.DEFAULTS`, numbers only.
const DISTRICT_DEFAULTS: [(&str, f64); 14] = [
    ("district_points", 24.0),
    ("water_depth", 24.0),
    ("district_smooth", 2.5),
    ("district_persist", 0.7),
    ("district_cliff", 4.0),
    ("district_min", 3.0),
    ("district_max", 0.4),
    ("tower_height", 32.0),
    ("tower_rise", 24.0),
    ("tower_gap", 8.0),
    ("tower_ring", 0.8),
    ("tower_crown", 32.0),
    ("tower_share", 0.6),
    ("tower_merge", 4.0),
];

impl Default for DistrictOptions {
    fn default() -> Self {
        DistrictOptions {
            points: 24,
            water_depth: 24,
            smooth: 2.5,
            persist: 0.7,
            cliff: 4,
            min: 3,
            max: 0.4,
            tower_height: 32,
            tower_rise: 24,
            tower_gap: 8,
            tower_ring: 0.8,
            tower_crown: 32,
            tower_share: 0.6,
            tower_merge: 4,
        }
    }
}

impl DistrictOptions {
    /// The options table over the module's defaults.
    pub fn from_json(values: &Value) -> Result<DistrictOptions> {
        let t = Table { values, defaults: &DISTRICT_DEFAULTS };
        Ok(DistrictOptions {
            points: t.int("district_points")?,
            water_depth: t.int("water_depth")?,
            smooth: t.float("district_smooth")?,
            persist: t.float("district_persist")?,
            cliff: t.int("district_cliff")?,
            min: t.int("district_min")?,
            max: t.float("district_max")?,
            tower_height: t.int("tower_height")?,
            tower_rise: t.int("tower_rise")?,
            tower_gap: t.int("tower_gap")?,
            tower_ring: t.float("tower_ring")?,
            tower_crown: t.int("tower_crown")?,
            tower_share: t.float("tower_share")?,
            tower_merge: t.int("tower_merge")?,
        })
    }
}

/// What `spot_holds` reads.
#[derive(Clone, Debug)]
pub struct HoldOptions {
    pub base_views: i64,
    pub view_time: f64,
    pub park_time: f64,
    pub overview_time: f64,
    pub overview_lead: f64,
}

impl HoldOptions {
    pub fn from_json(values: &Value) -> Result<HoldOptions> {
        let t = Table { values, defaults: &[] };
        Ok(HoldOptions {
            base_views: t.int("base_views")?,
            view_time: t.float("view_time")?,
            park_time: t.float("park_time")?,
            overview_time: t.float("overview_time")?,
            overview_lead: t.float("overview_lead")?,
        })
    }
}

/// The options of the district stage of `spot_views`.
#[derive(Clone, Debug)]
pub struct DistrictViewOptions {
    pub home_seen: f64,
    pub home_gain: f64,
    pub change_budget: f64,
    pub screen: [i64; 2],
}

/// The options of the tower stage.
#[derive(Clone, Debug)]
pub struct TowerViewOptions {
    pub limit: i64,
    pub fit: f64,
    pub close: i64,
    pub top: f64,
    pub fill: f64,
}

fn screen_of(values: &Value) -> Result<[i64; 2]> {
    match values.get("screen").and_then(Value::as_array).map(Vec::as_slice) {
        Some([w, h]) => Ok([whole(w).ok_or(ViewError::BadOption("screen"))?, whole(h).ok_or(ViewError::BadOption("screen"))?]),
        _ => Err(ViewError::BadOption("screen")),
    }
}

/// Every option the generator's stages from `spot_views` on read.
#[derive(Clone, Debug)]
pub struct ViewOptions {
    pub spots: spots::Options,
    pub holds: HoldOptions,
    pub districts: bool,
    pub district_views: DistrictViewOptions,
    pub towers: TowerViewOptions,
    pub detect: DistrictOptions,
    pub screen: [i64; 2],
}

impl ViewOptions {
    pub fn from_json(values: &Value) -> Result<ViewOptions> {
        let t = Table { values, defaults: &[] };
        let saved = values.get("saved_rotation").map_or(Ok(0), |v| whole(v).ok_or(ViewError::BadOption("saved_rotation")))?;
        let saved = u32::try_from(saved).map_err(|_| ViewError::BadOption("saved_rotation"))?;
        Ok(ViewOptions {
            spots: spots::Options::from_json(values, saved)?,
            holds: HoldOptions::from_json(values)?,
            districts: t.flag("districts")?,
            district_views: DistrictViewOptions {
                home_seen: t.float("home_seen")?,
                home_gain: t.float("home_gain")?,
                change_budget: t.float("change_budget")?,
                screen: screen_of(values)?,
            },
            towers: TowerViewOptions {
                limit: t.int("tower_views")?,
                fit: t.float("tower_fit")?,
                close: t.int("tower_close")?,
                top: t.float("tower_top")?,
                fill: t.float("tower_fill")?,
            },
            detect: DistrictOptions::from_json(values)?,
            screen: screen_of(values)?,
        })
    }
}
