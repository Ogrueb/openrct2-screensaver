//! The check's call driver for the install and live tasks: tagged arguments in, tagged answers out.
#![forbid(unsafe_code)]

use std::path::Path;
use std::time::Duration;

use livetasks::store::{update_plugin_store, StoreUpdate};
use livetasks::{bakelive, edits, fsutil, gallery, install, live, parks, playlists, registry, store, transfer};
use pipeline::assets::Assets;
use pipeline::Table;
use rctcall::serde_json::{json, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};

type Res<T> = Result<T, Failure>;

fn raised(what: impl std::fmt::Display) -> Failure {
    Failure::Raised(what.to_string())
}

/// Tagged JSON as plain JSON: tuples and sets as lists, dicts with string keys as objects.
fn plain(v: &Value) -> Value {
    if tagged::is_tagged(v) {
        if let Some(items) = tagged::items(v) {
            return Value::Array(items.iter().map(plain).collect());
        }
        if let Some(pairs) = tagged::pairs(v).filter(|p| p.iter().all(|(k, _)| k.is_string())) {
            return Value::Object(pairs.into_iter().map(|(k, x)| (k.as_str().unwrap_or_default().to_owned(), plain(x))).collect());
        }
        return v.clone();
    }
    match v {
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), plain(x))).collect()),
        other => other.clone(),
    }
}

fn text(v: &Value) -> Res<&str> {
    tagged::text(v).ok_or_else(|| raised(format!("not a string: {v}")))
}

fn opt_text(v: &Value) -> Res<Option<&str>> {
    if v.is_null() {
        Ok(None)
    } else {
        text(v).map(Some)
    }
}

fn truth(v: &Value) -> bool {
    parkdata::pyval::truthy(v)
}

fn table(v: &Value) -> Res<Table> {
    match plain(v) {
        Value::Object(m) => Ok(m),
        _ => Err(raised(format!("not a dict: {v}"))),
    }
}

fn texts(v: &Value) -> Res<Vec<String>> {
    match plain(v) {
        Value::Array(a) => a.iter().map(|x| x.as_str().map(str::to_owned).ok_or_else(|| raised("not a string"))).collect(),
        Value::String(s) => Ok(vec![s]),
        _ => Err(raised("not a list of strings")),
    }
}

fn pulled(v: &Value) -> Res<Vec<(String, bool)>> {
    let Value::Array(items) = plain(v) else { return Err(raised("not a list of pairs")) };
    items
        .iter()
        .map(|item| match item.as_array().map(Vec::as_slice) {
            Some([key, reset]) => Ok((key.as_str().unwrap_or_default().to_owned(), truth(reset))),
            _ => Err(raised("a pair is (key, reset)")),
        })
        .collect()
}

fn pairs_value(pairs: &[(String, bool)]) -> Value {
    Value::Array(pairs.iter().map(|(k, r)| json!([k, r])).collect())
}

fn answer(v: Value) -> Res<Answer> {
    Ok(Answer::of(v))
}

fn printed(result: Value, out: Vec<u8>) -> Res<Answer> {
    Ok(Answer { result, args: None, stdout: String::from_utf8_lossy(&out).into_owned() })
}

fn dispatch(assets: &Res<Assets>, call: &Call) -> Res<Answer> {
    let a = |name: &str| call.arg(name);
    let need = || assets.as_ref().map_err(Clone::clone);
    match call.func.as_str() {
        "mksequence.read_store" => answer(Value::Object(store::read_store(Path::new(text(a("store_path")?)?))?)),
        "mksequence.pull_edits" => answer(pairs_value(&edits::pull_edits(text(a("playlist_path")?)?, Path::new(text(a("store_path")?)?))?)),
        "mksequence.merge_edits" => {
            let stored = match plain(a("stored")?) {
                Value::Object(m) => Some(m),
                Value::Null => None,
                _ => return Err(raised("stored edits are a dict")),
            };
            answer(pairs_value(&edits::merge_edits(text(a("playlist_path")?)?, stored.as_ref())?))
        }
        "mksequence.pull_props" => {
            let (found, changed) = edits::pull_props(text(a("playlist_path")?)?, Path::new(text(a("store_path")?)?))?;
            answer(json!([found, changed]))
        }
        "mksequence.write_props" => answer(json!(edits::write_props(text(a("playlist_path")?)?, &table(a("props")?)?)?)),
        "mksequence.update_plugin_store" => {
            let result = table(a("result")?)?;
            let playlist = result.get("playlist").filter(|p| !p.is_null());
            let title_music = result.get("titleMusic").and_then(Value::as_str).unwrap_or("keep");
            let update = StoreUpdate {
                name: result.get("name").and_then(Value::as_str).ok_or_else(|| raised("'name'"))?,
                playlist,
                source: result.get("source").and_then(Value::as_str),
                title_music,
            };
            update_plugin_store(Path::new(text(a("store_path")?)?), &update, &pulled(a("pulled")?)?, truth(a("camera_log")?), truth(a("props_pulled")?))?;
            answer(Value::Null)
        }
        "mksequence.check_installable" => {
            registry::check_installable(Path::new(text(a("user_dir")?)?), truth(a("force")?))?;
            answer(Value::Null)
        }
        "mksequence.register_generator" => {
            answer(json!(registry::register_generator(Path::new(text(a("user_dir")?)?), text(a("name")?)?, opt_text(a("source")?)?.unwrap_or_default())?))
        }
        "mksequence.write_playlists_list" => {
            registry::write_playlists_list(Path::new(text(a("user_dir")?)?), &table(a("playlists")?)?)?;
            answer(Value::Null)
        }
        "mksequence.write_json_atomic" => {
            let kwargs = table(a("kwargs")?)?;
            let indent = kwargs.get("indent").and_then(Value::as_u64).map(|n| n as usize);
            let wait = a("wait")?.as_f64().unwrap_or(5.0);
            fsutil::write_json_atomic(Path::new(text(a("path")?)?), &plain(a("data")?), indent, Duration::from_secs_f64(wait.max(0.0)))?;
            answer(Value::Null)
        }
        "mksequence.live_build_paths" => {
            let (out, result) = registry::live_build_paths(text(a("name")?)?, Path::new(text(a("user_dir")?)?));
            answer(json!([out.to_string_lossy(), result.to_string_lossy()]))
        }
        "mksequence.task_result_path" => {
            answer(json!(registry::task_result_path(text(a("task")?)?, Path::new(text(a("user_dir")?)?)).to_string_lossy()))
        }
        "mksequence.registered_playlist" => answer(json!(registry::registered_playlist(text(a("name")?)?, Path::new(text(a("user_dir")?)?))?)),
        "mksequence.registered_playlists" => answer(Value::Object(registry::registered_playlists(Path::new(text(a("user_dir")?)?)))),
        "mksequence.live_build" => {
            let mut out = Vec::new();
            let code = live::live_build(need()?, text(a("name")?)?, Path::new(text(a("user_dir")?)?), truth(a("imported")?), &mut out)?;
            printed(json!(code), out)
        }
        "mksequence.bake_live" => {
            answer(json!(live::bake_live(text(a("source")?)?, text(a("name")?)?, Path::new(text(a("user_dir")?)?))?))
        }
        "mksequence.user_profile_files" => answer(json!(transfer::user_profile_files(text(a("playlist_path")?)?, Path::new(text(a("user_dir")?)?))?)),
        "mksequence.live_export" => {
            let mut out = Vec::new();
            let code = transfer::live_export(text(a("name")?)?, text(a("out")?)?, Path::new(text(a("user_dir")?)?), &mut out)?;
            printed(json!(code), out)
        }
        "mksequence.live_import" => {
            let mut out = Vec::new();
            let code = transfer::live_import(need()?, text(a("bundle_path")?)?, Path::new(text(a("user_dir")?)?), &mut out)?;
            printed(json!(code), out)
        }
        "mksequence.toml_string" => answer(json!(playlists::toml_string(text(a("text")?)?))),
        "mksequence.entry_file" => answer(json!(playlists::entry_file(text(a("path")?)?, text(a("playlist_path")?)?))),
        "mksequence.write_playlist_text" => {
            playlists::write_playlist_text(text(a("path")?)?, text(a("text")?)?)?;
            answer(Value::Null)
        }
        "mksequence.add_park_entry" => {
            let uncredited = matches!(a("author")?, Value::Bool(false));
            let (line, reason) = playlists::add_park_entry(&need()?.catalogue, text(a("playlist_path")?)?, text(a("park_path")?)?, uncredited)?;
            answer(json!([line, reason]))
        }
        "mksequence.new_playlist_target" => {
            let (name, file) = playlists::new_playlist_target(Path::new(text(a("user_dir")?)?), text(a("title")?)?)?;
            answer(json!([name, file]))
        }
        "mksequence.forget_old_live" => {
            playlists::forget_old_live(text(a("playlist")?)?, text(a("name")?)?, Path::new(text(a("user_dir")?)?))?;
            answer(Value::Null)
        }
        "mksequence.needs_import" => answer(json!(parks::needs_import(opt_text(a("reason")?)?))),
        "mksequence.read_park_list" => answer(json!(parks::read_park_list(Path::new(text(a("path")?)?))?)),
        "mksequence.live_add" => {
            let mut out = Vec::new();
            let code = parks::live_add(need()?, text(a("name")?)?, &texts(a("park_paths")?)?, Path::new(text(a("user_dir")?)?), opt_text(a("openrct2")?)?, &mut out)?;
            printed(json!(code), out)
        }
        "mksequence.draft_name" => answer(json!(parks::draft_name(&need()?.catalogue, &table(a("entry")?)?))),
        "mksequence.live_new" => {
            answer(json!(parks::live_new(need()?, text(a("folder")?)?, Path::new(text(a("user_dir")?)?), opt_text(a("openrct2")?)?)?))
        }
        "mksequence.live_new_parks" => answer(json!(parks::live_new_parks(
            need()?,
            &texts(a("park_paths")?)?,
            text(a("to")?)?,
            Path::new(text(a("user_dir")?)?),
            opt_text(a("openrct2")?)?
        )?)),
        "mksequence.gallery_park_details" => answer(rctcall::serde_json::to_value(gallery::gallery_park_details(need()?, text(a("path")?)?)?).map_err(raised)?),
        "mksequence.gallery_details" => {
            let mut out = Vec::new();
            let code = gallery::gallery_details(need()?, Path::new(text(a("list_file")?)?), Path::new(text(a("user_dir")?)?), &mut out)?;
            printed(json!(code), out)
        }
        "mksequence.live_copy" => answer(json!(parks::live_copy(text(a("name")?)?, text(a("to")?)?, Path::new(text(a("user_dir")?)?))?)),
        "mksequence.install_companions" => {
            let built = install::built_from_result(&plain(a("result")?))?;
            let (steps, changed) = install::install_companions(&built, Path::new(text(a("user_dir")?)?))?;
            answer(json!([steps, tagged::set(changed.into_iter().map(Value::from).collect())]))
        }
        "mksequence.install" => {
            let built = install::built_from_result(&plain(a("result")?))?;
            let steps = install::install(&built, Path::new(text(a("user_dir")?)?), &pulled(a("pulled")?)?, truth(a("camera_log")?), truth(a("props_pulled")?))?;
            answer(json!(steps))
        }
        "bakelive.describe" => answer(json!(bakelive::describe(&table(a("live")?)?)?)),
        "bakelive.bake" => {
            let user_dir = opt_text(a("user_dir")?)?.map(Path::new);
            answer(json!(bakelive::bake(text(a("playlist_path")?)?, &table(a("live")?)?, user_dir)?))
        }
        _ => Err(Failure::Unsupported),
    }
}

fn main() -> std::io::Result<()> {
    let assets = Assets::load().map_err(raised);
    rctcall::serve("livetasks", |call| dispatch(&assets, call))
}
