//! The build the game starts (`--live-build`) and the game's edits taken into the playlist's files.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use parkdata::companions::{slug, FILE_PREFIX};
use parkdata::livefile;
use pipeline::assets::Assets;
use pipeline::build::{build, Built, Progress, Request};
use pipeline::settings::write_park_settings;
use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::clock::now_ms;
use crate::edits::{merge_edits, write_props};
use crate::error::{Error, Result};
use crate::fsutil::write_json_atomic;
use crate::install::install_companions;
use crate::registry::{live_build_paths, registered_playlist};
use crate::task::message;

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// Writes the game's edits of the playlist `source` (sequence `name`) into its files, as `bakelive` does.
/// Returns a line saying what was taken in, or `None` when there was nothing.
pub fn bake_live(source: &str, name: &str, user_dir: &Path) -> Result<Option<String>> {
    let Some(live) = livefile::for_playlist(Path::new(source), name, Some(user_dir), false)? else {
        return Ok(None);
    };
    let summary = livefile::summary(&live)?;
    let count = |key: &str| summary.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let mut parts = Vec::new();
    if count("views") > 0 {
        parts.push(format!("views of {} park{}", count("views"), plural(count("views"))));
    }
    if count("resets") > 0 {
        parts.push(format!("reset {} park{}", count("resets"), plural(count("resets"))));
    }
    if count("props") > 0 {
        parts.push("properties".to_owned());
    }
    if summary.get("order").and_then(Value::as_bool) == Some(true) {
        parts.push("park order".to_owned());
    }
    if summary.get("use").and_then(Value::as_bool) == Some(true) {
        parts.push("parks ticked on or off".to_owned());
    }
    let empty = Map::new();
    let edits = live.get("edits").and_then(Value::as_object).unwrap_or(&empty);
    let props = live.get("props").and_then(Value::as_object).unwrap_or(&empty);
    merge_edits(source, Some(edits))?;
    write_props(source, props)?;
    let settings = write_park_settings(Path::new(source), &Value::Object(props.clone()))?;
    if !settings.is_empty() {
        parts.push(format!("park settings of {} (their profiles)", settings.join(", ")));
    }
    livefile::mark_baked(&live, Some(user_dir), "bake")?;
    let shown = if parts.is_empty() { "nothing new".to_owned() } else { parts.join(", ") };
    Ok(Some(format!("Took in your edits: {shown}; saved to {}", parkdata::pytext::basename(source))))
}

/// A park's square in the game's build pane.
#[derive(Serialize, Clone)]
struct State {
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    warnings: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restart: Option<i64>,
}

impl State {
    fn pending() -> State {
        State { key: None, name: None, state: "pending".into(), warnings: None, restart: None }
    }
}

/// The build's result file for the plugin: progress while it runs, the outcome at the end.
struct Report<'a> {
    path: &'a Path,
    sequence: &'a str,
    started: i64,
    states: Vec<State>,
    messages: Vec<Value>,
}

impl Report<'_> {
    fn note(&mut self, level: &str, text: &str, park: Option<&str>) {
        self.messages.push(message(level, text, park));
    }

    fn write(&self, fields: Vec<(&str, Value)>, outcome: bool) -> Result<()> {
        let mut data = Map::new();
        data.insert("buildVersion".into(), json!(1));
        data.insert("sequence".into(), json!(self.sequence));
        data.insert("started".into(), json!(self.started));
        data.insert("parkStates".into(), serde_json::to_value(&self.states)?);
        data.insert("messages".into(), Value::Array(self.messages.clone()));
        data.extend(fields.into_iter().map(|(k, v)| (k.to_owned(), v)));
        let data = Value::Object(data);
        if outcome {
            // (the outcome: tried for longer, and it must get there)
            return write_json_atomic(self.path, &data, None, Duration::from_secs(5));
        }
        if let Err(e) = write_json_atomic(self.path, &data, None, Duration::from_secs(1)) {
            // a progress update the game kept open: the next one, or the outcome, follows
            if matches!(e, Error::Io(_)) {
                eprintln!("progress not written: {e}");
            } else {
                return Err(e);
            }
        }
        Ok(())
    }

    fn progress(&mut self, i: usize, n: usize, park: &Progress, user_dir: &Path, imported: bool) {
        while self.states.len() < n {
            self.states.push(State::pending());
        }
        let done = matches!(park.state, "cached" | "built");
        let mut state = State {
            key: Some(park.key.clone()),
            name: Some(park.name.clone()),
            state: park.state.to_owned(),
            warnings: Some(park.warnings.len() as i64),
            restart: None,
        };
        if imported && done {
            // a park script not installed yet waits for a restart: its square shows that as it is built
            let waits = park
                .companions
                .iter()
                .filter(|c| !user_dir.join("plugin").join(format!("{FILE_PREFIX}{}.js", slug(c))).exists())
                .count() as i64;
            state.restart = Some(waits);
            state.warnings = state.warnings.map(|w| w + waits);
        }
        if i < self.states.len() {
            self.states[i] = state;
        }
        if park.state == "missing" {
            self.note("error", &format!("{}: park file not found, left out", park.name), Some(&park.key));
        }
        if done {
            for w in &park.warnings {
                self.note("warn", &format!("{}: {w}", park.name), Some(&park.key));
            }
        }
        if park.state == "pending" {
            return; // (written with the first park that starts)
        }
        let fields = vec![
            ("ok", Value::Null),
            ("park", json!(i + 1)),
            ("parks", json!(n)),
            ("parkName", json!(park.name)),
            ("parkKey", json!(park.key)),
        ];
        let _ = self.write(fields, false);
    }
}

/// Removes the leftovers of cancelled builds: temporary files of earlier result writes.
fn clear_leftovers(result_path: &Path) {
    let Some(folder) = result_path.parent() else { return };
    let own = format!("{}.", result_path.file_name().unwrap_or_default().to_string_lossy());
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stale = name.starts_with("tmp")
            && entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs_f64() > 60.0);
        if (name.starts_with(&own) && name.ends_with(".tmp")) || (name.starts_with("tmp") && name.ends_with(".tmp") && stale) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Builds the playlist installed as title sequence `name` while the game runs. The build goes to
/// `<user dir>/screensaver/build/live/<name>`; the plugin takes the result from `build-<name>.json` in the live
/// folder. Returns the process exit code.
pub fn live_build(assets: &Assets, name: &str, user_dir: &Path, imported: bool, out: &mut dyn Write) -> Result<i32> {
    let (out_dir, result_path) = live_build_paths(name, user_dir);
    if let Some(dir) = result_path.parent() {
        fs::create_dir_all(dir)?;
    }
    clear_leftovers(&result_path);
    let mut report = Report { path: &result_path, sequence: name, started: now_ms(), states: Vec::new(), messages: Vec::new() };
    match run_build(assets, name, user_dir, imported, &out_dir, &mut report, out) {
        Ok(()) => Ok(0),
        Err(e) => {
            eprintln!("{e}");
            let error = e.message();
            let failed = report.states.iter().find(|s| s.state == "failed").cloned();
            match failed {
                Some(f) => report.note("error", &format!("{}: {error}", f.name.unwrap_or_default()), f.key.as_deref()),
                None => report.note("error", &error, None),
            }
            report.write(vec![("ok", json!(false)), ("finished", json!(now_ms())), ("error", json!(error))], true)?;
            Ok(1)
        }
    }
}

fn run_build(
    assets: &Assets,
    name: &str,
    user_dir: &Path,
    imported: bool,
    out_dir: &Path,
    report: &mut Report<'_>,
    out: &mut dyn Write,
) -> Result<()> {
    report.write(vec![("ok", Value::Null)], false)?;
    let source = registered_playlist(name, user_dir)?;
    // the game's edits go into the playlist's own files first, so the playlist files always hold what plays
    if let Some(took) = bake_live(&source, name, user_dir)? {
        report.note("info", &took, None);
        report.write(vec![("ok", Value::Null)], false)?;
    }
    let cache = user_dir.join("screensaver").join("park-cache");
    let (out_text, cache_text) = (out_dir.to_string_lossy().into_owned(), cache.to_string_lossy().into_owned());
    let mut request = Request::new(&source, &out_text);
    request.cache_dir = Some(&cache_text);
    request.user_dir = Some(user_dir);
    request.skip_missing = true;
    let result = {
        let mut hear = |i: usize, n: usize, park: &Progress| report.progress(i, n, park, user_dir, imported);
        build(assets, &request, Some(&mut hear), out)?
    };
    if result.name != name {
        return Err(Error::value(format!("{source} is now named \"{}\"; install it with mksequence.py --install", result.name)));
    }
    if result.layout != pipeline::Layout::Plugin || !result.playlist.as_ref().is_some_and(parkdata::pyval::truthy) {
        return Err(Error::value(format!("{source} does not use the plugin layout; install it with mksequence.py --install")));
    }
    let mut warnings: Vec<String> = result.parks.iter().flat_map(|p| p.warnings.iter().map(move |w| format!("{}: {w}", p.name))).collect();
    let mut restart: Vec<(String, Option<String>)> = Vec::new();
    if imported {
        restart = after_import(&result, user_dir, report)?;
    }
    let built = report.states.iter().filter(|s| s.state == "built").count();
    let cached = report.states.iter().filter(|s| s.state == "cached").count();
    report.note("ok", &format!("Built {} park{} ({built} rebuilt, {cached} unchanged)", built + cached, plural(built + cached)), None);
    for (w, key) in restart.iter().rev() {
        report.note("warn", w, key.as_deref());
        warnings.push(w.clone());
    }
    let mut playlist = result.playlist.clone().unwrap_or(Value::Null);
    if let Value::Object(p) = &mut playlist {
        p.insert("source".into(), Value::from(result.source.as_str()));
    }
    report.write(
        vec![
            ("ok", json!(true)),
            ("finished", json!(now_ms())),
            ("playlist", playlist),
            ("titleMusic", json!(result.title_music)),
            ("warnings", json!(warnings)),
            ("live", result.live.clone().unwrap_or(Value::Null)),
        ],
        true,
    )?;
    writeln!(out, "built {}: {} park(s)", result.dir, result.parks.len())?;
    Ok(())
}

/// An imported playlist's park scripts go in now, but the game loads plugins only as it starts: one warning per
/// park, flagging its square like the park's own warnings.
fn after_import(result: &Built, user_dir: &Path, report: &mut Report<'_>) -> Result<Vec<(String, Option<String>)>> {
    let (_, changed) = install_companions(result, user_dir)?;
    let mut keys: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for p in &result.parks {
        keys.entry(p.saved_name.as_str()).or_default().push(p.key.clone());
    }
    for st in &mut report.states {
        st.warnings = Some(st.warnings.unwrap_or(0) - st.restart.take().unwrap_or(0));
    }
    let mut restart = Vec::new();
    for written in &result.companions {
        if !changed.contains(&written.file) {
            continue;
        }
        for park_name in &written.parks {
            let found = keys.get(park_name.as_str()).filter(|k| !k.is_empty()).cloned().unwrap_or_else(|| vec![String::new()]);
            for key in found {
                let key = (!key.is_empty()).then_some(key);
                let square = report.states.iter_mut().find(|st| key.is_some() && st.key == key);
                let shown = match square {
                    Some(st) => {
                        st.warnings = Some(st.warnings.unwrap_or(0) + 1);
                        st.name.clone().unwrap_or_default()
                    }
                    None => park_name.clone(),
                };
                restart.push((format!("{shown}: park script {} starts after a restart of the game", written.meta.name), key));
            }
        }
    }
    Ok(restart)
}
