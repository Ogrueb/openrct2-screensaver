//! The playlist's views file: each saved park is pinned ("arranged"), so it plays as drawn.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pipeline::edits::{load_edits, save_edits};
use serde_json::{json, Value};

use crate::drawn::DrawnView;
use crate::Result;

pub struct Store {
    path: PathBuf,
    /// The screen the views are drawn for; the plugin keeps their framing in another.
    screen: Option<(i64, i64)>,
    lock: Mutex<()>,
}

impl Store {
    pub fn new(path: PathBuf, screen: Option<(i64, i64)>) -> Store {
        Store { path, screen, lock: Mutex::new(()) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&self, key: &str, views: &[DrawnView]) -> Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut edits = load_edits(&self.path)?;
        let mut edit = json!({"arranged": true, "views": views.iter().map(DrawnView::to_json).collect::<Vec<_>>()});
        if let (Some(screen), Some(table)) = (self.screen, edit.as_object_mut()) {
            table.insert("screen".to_owned(), json!([screen.0, screen.1]));
        }
        edits.insert(key.to_owned(), edit);
        save_edits(&self.path, &edits)?;
        Ok(())
    }

    /// Drops a park's views, kept in the `.bak.json` file as an editor reset does.
    pub fn reset(&self, key: &str) -> Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut edits = load_edits(&self.path)?;
        if let Some(dropped) = edits.shift_remove(key) {
            let path = self.path.to_string_lossy().into_owned();
            let backup = PathBuf::from(format!("{}.bak.json", parkdata::pytext::splitext(&path).0));
            let mut kept = load_edits(&backup)?;
            kept.insert(key.to_owned(), dropped);
            save_edits(&backup, &kept)?;
            save_edits(&self.path, &edits)?;
        }
        Ok(())
    }
}

/// Used by tests and callers that only need a views value.
pub fn as_value(views: &[DrawnView]) -> Vec<Value> {
    views.iter().map(DrawnView::to_json).collect()
}
