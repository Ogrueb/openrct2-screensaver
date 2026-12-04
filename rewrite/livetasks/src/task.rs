//! A task's result file in the live folder, which the plugin reads: its fields and the messages for the game's pane.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::clock::now_ms;
use crate::error::{Error, Result};
use crate::fsutil::write_json_atomic;
use crate::registry::task_result_path;

/// The version of the task result files.
pub const TASK_VERSION: i64 = 1;

/// A message of the game's pane: its level, text, the park it is about and any extra members.
pub fn message(level: &str, text: &str, park: Option<&str>) -> Value {
    let mut m = Map::new();
    m.insert("level".into(), Value::from(level));
    m.insert("text".into(), Value::from(text));
    if let Some(park) = park.filter(|p| !p.is_empty()) {
        m.insert("park".into(), Value::from(park));
    }
    Value::Object(m)
}

/// The result file of one bundle task (`task-<name>.json`).
pub struct Task {
    path: PathBuf,
    messages: Vec<Value>,
    fields: Map<String, Value>,
}

impl Task {
    /// Starts a task's result file; `base` are the members every write carries.
    pub fn new(task: &str, user_dir: &Path, base: &[(&str, Value)]) -> Result<Task> {
        let path = task_result_path(task, user_dir);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut fields: Map<String, Value> = base.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        fields.insert("taskVersion".into(), Value::from(TASK_VERSION));
        fields.insert("task".into(), Value::from(task));
        fields.insert("started".into(), Value::from(now_ms()));
        Ok(Task { path, messages: Vec::new(), fields })
    }

    pub fn note(&mut self, level: &str, text: &str, park: Option<&str>) {
        self.messages.push(message(level, text, park));
    }

    /// A note with one more member (`installed`, in milliseconds).
    pub fn note_with(&mut self, level: &str, text: &str, park: Option<&str>, key: &str, value: Value) {
        let mut m = message(level, text, park);
        if let Value::Object(map) = &mut m {
            map.insert(key.to_owned(), value);
        }
        self.messages.push(m);
    }

    /// Sets members and writes the file.
    pub fn write(&mut self, more: &[(&str, Value)]) -> Result<()> {
        for (k, v) in more {
            self.fields.insert((*k).to_owned(), v.clone());
        }
        let mut data = self.fields.clone();
        data.insert("messages".into(), Value::Array(self.messages.clone()));
        write_json_atomic(&self.path, &Value::Object(data), None, Duration::from_secs(5))
    }

    /// The outcome of a task that went well.
    pub fn finish(&mut self, more: &[(&str, Value)]) -> Result<()> {
        let mut all = vec![("ok", Value::Bool(true)), ("finished", json!(now_ms()))];
        all.extend(more.iter().cloned());
        self.write(&all)
    }

    /// The outcome of a task that failed: the error to stderr, a note and the result file; the exit status.
    pub fn failed(&mut self, what: &str, e: &Error) -> Result<i32> {
        eprintln!("{e}");
        let error = e.message();
        self.note("error", &format!("{what} failed: {error}"), None);
        self.write(&[("ok", Value::Bool(false)), ("finished", json!(now_ms())), ("error", Value::from(error))])?;
        Ok(1)
    }
}
