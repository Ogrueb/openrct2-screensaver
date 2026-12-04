//! Performance suites (`perf/*.toml`): the cells with the base settings under them, and the order they run in.

use std::path::Path;

use indexmap::IndexMap;
use parkdata::pyjson::float_repr;
use parkdata::pytext;
use pipeline::text::python_repr;
use serde_json::{Map, Value};

use crate::error::{Error, Result};

/// A TOML number: a whole number or a fraction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn from_value(v: &Value) -> Option<Num> {
        match v {
            Value::Number(n) => n.as_i64().map(Num::Int).or_else(|| n.as_f64().map(Num::Float)),
            _ => None,
        }
    }

    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }

    /// `int(x)`.
    pub fn trunc(self) -> i64 {
        match self {
            Num::Int(i) => i,
            Num::Float(f) => f.trunc() as i64,
        }
    }

    /// `str(x)`.
    pub fn text(self) -> String {
        match self {
            Num::Int(i) => i.to_string(),
            Num::Float(f) => float_repr(f),
        }
    }
}

/// One cell of a suite with the base settings merged in. Keys the tools do not read stay in `extra`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub config: IndexMap<String, Map<String, Value>>,
    pub settings: Map<String, Value>,
    pub build: Map<String, Value>,
    pub flags: Vec<String>,
    pub engine: String,
    pub playlist: Option<String>,
    pub extra: Map<String, Value>,
}

impl Cell {
    pub fn name(&self) -> Result<&str> {
        match self.extra.get("name") {
            Some(Value::String(s)) => Ok(s),
            _ => Err(Error::value("a cell needs a name")),
        }
    }

    /// The cell as the dict the Python tools pass around.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("config".into(), Value::Object(self.config.iter().map(|(k, v)| (k.clone(), Value::Object(v.clone()))).collect()));
        m.insert("settings".into(), Value::Object(self.settings.clone()));
        m.insert("build".into(), Value::Object(self.build.clone()));
        m.insert("flags".into(), Value::Array(self.flags.iter().cloned().map(Value::String).collect()));
        m.insert("engine".into(), Value::String(self.engine.clone()));
        m.insert("playlist".into(), self.playlist.clone().map_or(Value::Null, Value::String));
        for (k, v) in &self.extra {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }

    /// `config` as a JSON table.
    pub fn config_value(&self) -> Value {
        Value::Object(self.config.iter().map(|(k, v)| (k.clone(), Value::Object(v.clone()))).collect())
    }
}

#[derive(Debug, Clone)]
pub struct Suite {
    pub path: String,
    pub cells: Vec<Cell>,
    /// Every key of the file, with the defaults filled in.
    pub raw: Map<String, Value>,
}

impl Suite {
    fn number(&self, key: &str) -> Result<Num> {
        self.raw.get(key).and_then(Num::from_value).ok_or_else(|| Error::value(format!("the suite's {key} is not a number")))
    }

    pub fn name(&self) -> &Value {
        self.raw.get("name").unwrap_or(&Value::Null)
    }

    pub fn seconds(&self) -> Result<Num> {
        self.number("seconds")
    }

    pub fn warmup(&self) -> Result<Num> {
        self.number("warmup")
    }

    pub fn cooldown(&self) -> Result<Num> {
        self.number("cooldown")
    }

    pub fn repeats(&self) -> Result<i64> {
        match self.number("repeats")? {
            Num::Int(i) => Ok(i),
            Num::Float(_) => Err(Error::value("'float' object cannot be interpreted as an integer")),
        }
    }

    pub fn playlist(&self) -> Option<&str> {
        self.raw.get("playlist").and_then(Value::as_str)
    }

    /// The suite's A/B pairs when it has any.
    pub fn pairs(&self) -> Option<&Value> {
        self.raw.get("pairs").filter(|p| parkdata::pyval::truthy(p))
    }

    /// The suite as the dict `load_suite` returns.
    pub fn to_value(&self) -> Value {
        let mut m = self.raw.clone();
        m.insert("_path".into(), Value::String(self.path.clone()));
        m.insert("cells".into(), Value::Array(self.cells.iter().map(Cell::to_value).collect()));
        Value::Object(m)
    }
}

fn table<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>> {
    v.as_object().ok_or_else(|| Error::value(format!("{what} is not a table")))
}

/// `list(value)`: the items of a list, the letters of a text, the keys of a table.
fn listed(v: &Value) -> Result<Vec<String>> {
    let text = |x: &Value| x.as_str().map(str::to_owned).ok_or_else(|| Error::value("a flag is a text"));
    match v {
        Value::Array(a) => a.iter().map(text).collect(),
        Value::String(s) => Ok(s.chars().map(|c| c.to_string()).collect()),
        Value::Object(m) => Ok(m.keys().cloned().collect()),
        _ => Err(Error::value("object is not iterable")),
    }
}

/// The base settings with a cell's on top (tables merged a level deep).
pub fn merge_cell(base: &Map<String, Value>, cell: &Map<String, Value>) -> Result<Cell> {
    let mut out = Cell {
        config: IndexMap::new(),
        settings: Map::new(),
        build: Map::new(),
        flags: Vec::new(),
        engine: "default".into(),
        playlist: None,
        extra: Map::new(),
    };
    for src in [base, cell] {
        for (key, value) in src {
            match key.as_str() {
                "config" => {
                    for (section, values) in table(value, "config")? {
                        let target = out.config.entry(section.clone()).or_default();
                        for (k, v) in table(values, "a config section")? {
                            target.insert(k.clone(), v.clone());
                        }
                    }
                }
                "settings" | "build" => {
                    let target = if key == "settings" { &mut out.settings } else { &mut out.build };
                    for (k, v) in table(value, key)? {
                        target.insert(k.clone(), v.clone());
                    }
                }
                "flags" => out.flags.extend(listed(value)?),
                "engine" => out.engine = value.as_str().ok_or_else(|| Error::value("an engine is a name"))?.to_owned(),
                "playlist" => {
                    out.playlist = match value {
                        Value::Null => None,
                        Value::String(s) => Some(s.clone()),
                        _ => return Err(Error::value("a playlist is a path")),
                    }
                }
                _ => {
                    out.extra.insert(key.clone(), value.clone());
                }
            }
        }
    }
    Ok(out)
}

/// Reads a suite file, filling in the defaults and merging the base settings into each cell.
pub fn load_suite(path: &Path) -> Result<Suite> {
    let text = String::from_utf8(std::fs::read(path)?).map_err(|e| Error::value(e.to_string()))?;
    let parsed: toml::Table = toml::from_str(&text)?;
    let Value::Object(mut raw) = serde_json::to_value(parsed)? else {
        return Err(Error::value("a suite is a table"));
    };
    let full = pytext::abspath(&pytext::path_text(path));
    if !raw.contains_key("name") {
        let file = pytext::basename(&full);
        raw.insert("name".into(), Value::String(pytext::splitext(file).0.to_owned()));
    }
    for (key, default) in [("seconds", 600), ("repeats", 1), ("warmup", 30), ("cooldown", 10)] {
        raw.entry(key).or_insert(Value::from(default));
    }
    raw.entry("base").or_insert_with(|| Value::Object(Map::new()));
    let listed_cells: Vec<Value> = match raw.get("cell") {
        Some(Value::Array(a)) if !a.is_empty() => a.clone(),
        Some(v) if parkdata::pyval::truthy(v) && !v.is_array() => return Err(Error::value("cell is not a list")),
        _ => vec![serde_json::json!({"name": "base"})],
    };
    let names = listed_cells
        .iter()
        .map(|c| table(c, "a cell")?.get("name").cloned().ok_or_else(|| Error::value("'name'")))
        .collect::<Result<Vec<Value>>>()?;
    for (i, name) in names.iter().enumerate() {
        if names[..i].contains(name) {
            return Err(Error::value(format!("cell names must differ: {}", python_repr(&Value::Array(names.clone())))));
        }
    }
    let base = table(raw.get("base").unwrap_or(&Value::Null), "base")?.clone();
    let cells = listed_cells.iter().map(|c| merge_cell(&base, table(c, "a cell")?)).collect::<Result<Vec<_>>>()?;
    Ok(Suite { path: full, cells, raw })
}

/// `(cell, repeat)` in interleaved order: A B C, then C B A, and so on, so slow drift (heat, background work)
/// lands on every cell alike.
pub fn cell_order<T: Clone>(cells: &[T], repeats: i64) -> Vec<(T, i64)> {
    let mut order = Vec::new();
    for r in 0..repeats.max(0) {
        if r % 2 == 0 {
            order.extend(cells.iter().map(|c| (c.clone(), r)));
        } else {
            order.extend(cells.iter().rev().map(|c| (c.clone(), r)));
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_alternates() {
        let order = cell_order(&["a", "b"], 3);
        let names: Vec<&str> = order.iter().map(|o| o.0).collect();
        assert_eq!(names, ["a", "b", "b", "a", "a", "b"]);
    }

    #[test]
    fn merging_goes_a_level_deep() {
        let base: Map<String, Value> = serde_json::from_str(r#"{"config": {"general": {"a": 1}}, "flags": ["--x"]}"#).unwrap();
        let cell: Map<String, Value> = serde_json::from_str(r#"{"name": "c", "config": {"general": {"b": 2}}, "flags": ["--y"]}"#).unwrap();
        let merged = merge_cell(&base, &cell).unwrap();
        assert_eq!(merged.config["general"].len(), 2);
        assert_eq!(merged.flags, ["--x", "--y"]);
    }
}
