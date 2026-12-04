//! The generator's option defaults and fixed settings.

use serde_json::{Map, Value};

pub type Table = Map<String, Value>;

const VIEW_DEFAULTS: &str = include_str!("view_defaults.json");

/// The `[views]` options a playlist can set, with their defaults, in the order the settings page lists them.
pub fn view_defaults() -> Table {
    match serde_json::from_str(VIEW_DEFAULTS) {
        Ok(Value::Object(table)) => table,
        _ => Table::new(),
    }
}

/// The defaults with a playlist's `[views]` table and then command-line overrides over them.
pub fn merged_defaults(views: Option<&Value>, overrides: Option<&Table>) -> Table {
    let mut out = view_defaults();
    if let Some(Value::Object(own)) = views {
        out.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    if let Some(extra) = overrides {
        out.extend(extra.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    out
}

/// `motion = "static"`: nothing pans, so no ride pans, beads or nudges.
pub fn static_motion() -> Table {
    json_table(&[("pan", 0.0.into()), ("overview_pan", 0.0.into()), ("ride_pans", 0.into()), ("beads", false.into()), ("nudge", 0.into())])
}

/// `route = "random"`: the steps that came with the circuit are off.
pub fn random_route() -> Table {
    json_table(&[
        ("districts", false.into()),
        ("tower_views", 0.into()),
        ("nudge", 0.into()),
        ("beads", false.into()),
        ("pan_timing", false.into()),
        ("ride_pans", 0.into()),
    ])
}

fn json_table(pairs: &[(&str, Value)]) -> Table {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect()
}

/// The share of views `pan_timing` does not time (listed and companion views) under `pan = "auto"`.
pub const AUTO_PAN: f64 = 0.6;
pub const MAX_LOCATION: i64 = 255;
pub const MAX_WAIT_MS: i64 = 65535;
pub const PLUGIN_PARK_WAIT_MS: i64 = 4 * 60 * 60 * 1000;
pub const ANIMATION_VIEWS: i64 = 4;
pub const CUE_HOLD: f64 = 5.0;
pub const PAN_CHANGES: [&str; 3] = ["start", "end", "off"];
pub const TITLE_MUSIC: [&str; 4] = ["keep", "ride", "theme", "off"];
pub const TITLES: [&str; 3] = ["overview", "on", "off"];

/// How a built sequence is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Plugin,
    Stock,
}

impl Layout {
    pub const NAMES: [&'static str; 2] = ["plugin", "stock"];

    pub fn parse(text: &str) -> Option<Layout> {
        match text {
            "plugin" => Some(Layout::Plugin),
            "stock" => Some(Layout::Stock),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::Plugin => "plugin",
            Layout::Stock => "stock",
        }
    }
}
