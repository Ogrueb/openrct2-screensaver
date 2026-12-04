//! What the drawing page is told about the playlist: each park's views, drawn and generated.

use std::path::Path;

use pipeline::edits::{load_edits, pinned};
use pipeline::settings::{scale_views, zoom_offset};
use routes::View;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::plan::ContentBox;
use crate::Result;

/// The view keys the page is given.
const VIEW_KEYS: [&str; 12] = ["x", "y", "z", "rotation", "zoom", "hold", "manual", "overview", "holdSet", "pan", "panChanges", "zoomThreshold"];

/// What the page needs of a built park.
#[derive(Debug, Clone)]
pub struct DrawPark {
    pub key: String,
    pub name: String,
    pub file_name: String,
    pub content_box: Option<ContentBox>,
    pub views: Vec<View>,
    /// The generated views, when the park plays drawn ones.
    pub default_views: Option<Vec<View>>,
    /// The screen the park's saved views were framed for.
    pub view_screen: Option<[f64; 2]>,
    /// The park file's bytes, which name its renders.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenSize {
    pub width: i64,
    pub height: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParkState {
    pub key: String,
    pub name: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "box")]
    pub content_box: Option<ContentBox>,
    pub saved: bool,
    pub views: Vec<Value>,
    pub generated: Vec<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageState {
    pub sequence: String,
    pub screen: ScreenSize,
    pub timing: Value,
    #[serde(rename = "screenSource")]
    pub screen_source: String,
    #[serde(rename = "viewsFile")]
    pub views_file: String,
    pub parks: Vec<ParkState>,
}

fn keep(views: &[View]) -> Vec<Value> {
    views
        .iter()
        .map(|v| match v.to_json() {
            Value::Object(m) => Value::Object(VIEW_KEYS.iter().filter_map(|k| m.get(*k).map(|x| ((*k).to_owned(), x.clone()))).collect::<Map<_, _>>()),
            other => other,
        })
        .collect()
}

/// The page's state: views framed for another screen are shown as the plugin plays them on this one, whole zoom
/// levels out or in (generated views: the playlist's window; saved ones: the screen they were drawn for).
pub fn page_state(
    sequence: &str,
    parks: &[DrawPark],
    design: Option<[f64; 2]>,
    screen: (i64, i64),
    source: &str,
    store_path: &Path,
    timing: Value,
) -> Result<PageState> {
    let edits = load_edits(store_path)?;
    let window = Some([screen.0 as f64, screen.1 as f64]);
    let design = design.or_else(|| {
        let default = pipeline::defaults::view_defaults();
        let pair = default.get("window")?.as_array()?.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()?;
        Some([*pair.first()?, *pair.get(1)?])
    });
    let mut out = Vec::new();
    for park in parks {
        let saved = match edits.get(&park.key) {
            Some(edit) => pinned(edit)?,
            None => false,
        };
        let source_views = park.default_views.as_deref().unwrap_or(&park.views);
        let generated = scale_views(source_views, zoom_offset(design, window));
        let views = if park.default_views.is_some() { scale_views(&park.views, zoom_offset(park.view_screen, window)) } else { generated.clone() };
        out.push(ParkState {
            key: park.key.clone(),
            name: park.name.clone(),
            file_name: park.file_name.clone(),
            content_box: park.content_box.clone(),
            saved,
            views: keep(&views),
            generated: keep(&generated),
        });
    }
    Ok(PageState {
        sequence: sequence.to_owned(),
        screen: ScreenSize { width: screen.0, height: screen.1 },
        timing,
        screen_source: source.to_owned(),
        views_file: store_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        parks: out,
    })
}
