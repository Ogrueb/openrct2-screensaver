//! The playlist as stored for the plugin (`RCTScreensaver.playlist`).

use std::time::{SystemTime, UNIX_EPOCH};

use parkdata::pyval::{float_value, to_float, to_int};
use routes::View;
use serde_json::{json, Map, Value};
use viewgen::pyround::round_to;

use crate::defaults::Table;
use crate::error::{Error, Result};
use crate::park::Park;
use crate::text::truthy;

/// The members of a view the plugin reads; a hand-set view also carries `manual`.
const VIEW_KEYS: [&str; 18] = [
    "x", "y", "z", "rotation", "zoom", "hold", "overview", "animation", "show", "fixed", "pan", "panChanges", "inertia", "zoomThreshold",
    "path", "pathStep", "showAt", "cue",
];

fn plugin_views(views: &[View], manual: bool) -> Value {
    let list = views
        .iter()
        .map(|v| {
            let table = match v.to_json() {
                Value::Object(t) => t,
                _ => Map::new(),
            };
            let mut out = Map::new();
            for key in VIEW_KEYS.iter().take(6).chain(manual.then_some(&"manual")).chain(VIEW_KEYS.iter().skip(6)) {
                if let Some(value) = table.get(*key) {
                    out.insert((*key).to_owned(), value.clone());
                }
            }
            Value::Object(out)
        })
        .collect();
    Value::Array(list)
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The playlist for the plugin. `screen` is the window the generated views were judged in; `defaults` (the
/// playlist's `[views]` over the defaults) gives the change, arrival and return holds times `time_scale`;
/// `titles` overrides the viewer's own setting each time playback starts.
pub fn playlist_data(name: &str, parks: &[Park], screen: Option<&Value>, defaults: Option<&Table>, titles: Option<&str>) -> Result<Value> {
    let mut entries = Vec::new();
    for p in parks {
        let mut entry = Map::new();
        entry.insert("key".into(), json!(p.key));
        entry.insert("name".into(), json!(p.name));
        if let Some(author) = p.author.as_ref().filter(|a| !a.is_empty()) {
            entry.insert("author".into(), json!(author));
        }
        entry.insert("fileName".into(), json!(p.file_name));
        entry.insert("load".into(), json!(p.load.ok_or_else(|| Error::value("a park needs its LOAD index"))?));
        entry.insert("views".into(), plugin_views(&p.views, true));
        if let Some(defaults) = &p.default_views {
            entry.insert("handSet".into(), json!(true));
            if let Some(screen) = p.view_screen.as_ref().filter(|s| truthy(s)) {
                entry.insert("viewScreen".into(), screen.clone());
            }
            entry.insert("defaultViews".into(), plugin_views(defaults, false));
        }
        if let Some(settings) = p.settings.as_object().filter(|s| !s.is_empty()) {
            entry.insert("settings".into(), Value::Object(settings.clone()));
        }
        if let Some(area) = p.content_box.as_ref().filter(|b| truthy(b)) {
            entry.insert("box".into(), area.clone());
        }
        if let Some(bounds) = p.bounds.as_ref().filter(|b| truthy(b)) {
            entry.insert("bounds".into(), bounds.clone());
            entry.insert("viewCount".into(), json!(p.view_count));
        }
        if p.park_time.is_some_and(|t| t != 0.0) {
            entry.insert("parkTime".into(), float_value(p.park_time.unwrap_or(0.0)));
        }
        if p.views.iter().any(|v| v.pan.is_some_and(|x| x != 0.0)) {
            entry.insert("panTolerance".into(), json!(p.pan_tolerance));
        }
        if !p.return_pan {
            entry.insert("returnPan".into(), json!(false));
        }
        if !p.variants.is_empty() && p.default_views.is_none() {
            let alternatives: Vec<Value> = p
                .variants
                .iter()
                .map(|alt| {
                    let mut one = Map::new();
                    one.insert("views".into(), plugin_views(&alt.views, false));
                    one.insert("parkTime".into(), float_value(alt.park_time));
                    if alt.reverse {
                        one.insert("reverse".into(), json!(true));
                    }
                    Value::Object(one)
                })
                .collect();
            entry.insert("variants".into(), Value::Array(alternatives));
        }
        entries.push(Value::Object(entry));
    }
    let mut data = Map::new();
    data.insert("version".into(), json!(1));
    data.insert("sequence".into(), json!(name));
    data.insert("parks".into(), Value::Array(entries));
    if let Some(defaults) = defaults.filter(|d| !d.is_empty()) {
        let get = |key: &str| defaults.get(key).ok_or_else(|| Error::value(format!("missing option {key}")));
        let scale = to_float(get("time_scale")?)?;
        for (key, opt) in [("changeHold", "change_hold"), ("arriveHold", "arrive_hold"), ("returnHold", "return_hold")] {
            data.insert(key.into(), float_value(round_to(to_float(get(opt)?)? * scale, 2)));
        }
        data.insert("inertia".into(), json!(truthy(get("inertia")?)));
        data.insert("panChanges".into(), get("pan_changes")?.clone());
    }
    data.insert("built".into(), json!(now_ms()));
    if let Some(screen) = screen.filter(|s| truthy(s)) {
        let pair = screen.as_array().filter(|a| a.len() == 2).ok_or_else(|| Error::value("screen is (width, height)"))?;
        data.insert("screen".into(), json!([to_int(&pair[0])?, to_int(&pair[1])?]));
    }
    if let Some(titles) = titles.filter(|t| !t.is_empty()) {
        data.insert("titles".into(), json!(titles));
    }
    Ok(Value::Object(data))
}
