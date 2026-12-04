#![forbid(unsafe_code)]
//! The check's call driver for `importparks.py` and `bundle.py`.

use std::collections::BTreeSet;
use std::path::Path;

use imports::bundle::{self, ManifestPark};
use imports::importer::{self, ImportState};
use imports::owners::{self, Owners};
use imports::record::Record;
use parkdata::nedesigns::Catalogue;
use rctcall::serde_json::{json, Map, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};

type Reply = Result<Answer, Failure>;

fn fail<T>(text: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Raised(text.into()))
}

fn text(call: &Call, name: &str) -> Result<String, Failure> {
    match tagged::text(call.arg(name)?) {
        Some(s) => Ok(s.to_owned()),
        None => fail(format!("{name}: a string was expected")),
    }
}

fn text_list(call: &Call, name: &str) -> Result<Vec<String>, Failure> {
    let Some(items) = tagged::items(call.arg(name)?) else { return fail(format!("{name}: a list was expected")) };
    items.iter().map(|v| tagged::text(v).map(str::to_owned).ok_or_else(|| Failure::Raised("a string was expected".into()))).collect()
}

fn bytes(call: &Call, name: &str) -> Result<Vec<u8>, Failure> {
    Ok(tagged::bytes(call.arg(name)?)?)
}

fn answer(v: Value) -> Reply {
    Ok(Answer::of(v))
}

fn owners_from(v: &Value) -> Result<Owners, Failure> {
    let pairs = tagged::pairs(v).ok_or_else(|| Failure::Raised("owners: a dict was expected".into()))?;
    pairs
        .into_iter()
        .map(|(k, x)| {
            let name = k.as_str().ok_or_else(|| Failure::Raised("owners: a key is not text".into()))?.to_owned();
            Ok((name, rctcall::serde_json::from_value(x.clone())?))
        })
        .collect()
}

fn string_map(v: &Value) -> Result<indexmap::IndexMap<String, String>, Failure> {
    let pairs = tagged::pairs(v).ok_or_else(|| Failure::Raised("a dict was expected".into()))?;
    pairs
        .into_iter()
        .map(|(k, x)| match (k.as_str(), x.as_str()) {
            (Some(k), Some(x)) => Ok((k.to_owned(), x.to_owned())),
            _ => fail("a dict of strings was expected"),
        })
        .collect()
}

fn string_set(v: &Value) -> Result<BTreeSet<String>, Failure> {
    let items = tagged::items(v).ok_or_else(|| Failure::Raised("a set was expected".into()))?;
    items.iter().map(|x| x.as_str().map(str::to_owned).ok_or_else(|| Failure::Raised("a string was expected".into()))).collect()
}

fn owners_value(o: &Owners) -> Result<Value, Failure> {
    Ok(rctcall::serde_json::to_value(o)?)
}

fn map_value(m: &indexmap::IndexMap<String, String>) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect())
}

fn set_value(s: &BTreeSet<String>) -> Value {
    tagged::set(s.iter().cloned().map(Value::String).collect())
}

fn state_from(v: &Value) -> Result<ImportState, Failure> {
    let f = tagged::object(v, "Namespace").ok_or_else(|| Failure::Raised("args: a Namespace was expected".into()))?;
    let get = |k: &str| f.get(k).ok_or_else(|| Failure::Raised(format!("args has no {k}")));
    Ok(ImportState {
        openrct2: get("openrct2")?.as_str().map(str::to_owned),
        force: get("force")?.as_bool().unwrap_or(false),
        known: string_map(get("known")?)?,
        owners: owners_from(get("owners")?)?,
        claimed: string_set(get("claimed")?)?,
        installed: string_map(get("installed")?)?,
    })
}

fn state_value(s: &ImportState) -> Result<Value, Failure> {
    Ok(json!({"__obj__": "Namespace", "fields": {
        "openrct2": s.openrct2, "force": s.force, "known": map_value(&s.known),
        "owners": owners_value(&s.owners)?, "claimed": set_value(&s.claimed), "installed": map_value(&s.installed)}}))
}

fn records_from(v: &Value) -> Result<Vec<Record>, Failure> {
    let items = tagged::items(v).ok_or_else(|| Failure::Raised("records: a list was expected".into()))?;
    items.iter().map(|r| Ok(rctcall::serde_json::from_value(r.clone())?)).collect()
}

fn catalogue(slot: &mut Option<Catalogue>) -> &Catalogue {
    slot.get_or_insert_with(Catalogue::shipped)
}

fn main() -> std::io::Result<()> {
    let mut shipped: Option<Catalogue> = None;
    rctcall::serve("imports", |call| -> Reply {
        let fname = call.func.as_str();
        match fname {
            "bundle.safe_member" => answer(Value::String(bundle::safe_member(&text(call, "name")?)?.to_owned())),
            "bundle.sha256" => answer(Value::String(bundle::sha256(Path::new(&text(call, "path")?))?)),
            "bundle.find_park" => {
                let want: ManifestPark = rctcall::serde_json::from_value(call.arg("want")?.clone())?;
                let folder = match call.arg("folder")? {
                    Value::Null => None,
                    v => tagged::text(v).map(str::to_owned),
                };
                let found = bundle::find_park(folder.as_deref(), &want)?;
                answer(found.map_or(Value::Null, |p| Value::String(p.to_string_lossy().into_owned())))
            }
            "importparks.download_name" => answer(Value::String(importer::download_name(&text(call, "path")?))),
            "importparks.file_slug" => answer(Value::String(importer::file_slug(&text(call, "name")?))),
            "importparks.toml_string" => answer(Value::String(importer::toml_string(&text(call, "text")?))),
            "importparks.object_id" => {
                let id = owners::object_id(&text(call, "name")?, &bytes(call, "blob")?);
                answer(id.map_or(Value::Null, Value::String))
            }
            "importparks.downloads" => {
                let each = call.arg("each")?.as_bool().unwrap_or(false);
                answer(json!(importer::downloads(&text_list(call, "paths")?, each)?))
            }
            "importparks.load_owners" => {
                answer(owners_value(&owners::load_owners(Path::new(&text(call, "user_dir")?))?)?)
            }
            "importparks.installed_objects" => {
                let owners = match call.arg("owners")? {
                    Value::Null => Owners::new(),
                    v => owners_from(v)?,
                };
                let found = owners::installed_objects(Path::new(&text(call, "user_dir")?), &owners)?;
                answer(map_value(&found))
            }
            "importparks.save_owners" => {
                let mut owners = owners_from(call.arg("owners")?)?;
                let claimed = string_set(call.arg("claimed")?)?;
                owners::save_owners(Path::new(&text(call, "user_dir")?), &mut owners, &text(call, "source")?, &claimed)?;
                let mut args = call.args.clone();
                if let Some(slot) = args.get_mut(1) {
                    *slot = owners_value(&owners)?;
                }
                Ok(Answer { result: Value::Null, args: Some(args), stdout: String::new() })
            }
            "importparks.known_hashes" => answer(map_value(&importer::known_hashes(&text_list(call, "dirs")?)?)),
            "importparks.gzipped" => answer(tagged::bytes_value(&importer::gzipped(&bytes(call, "data")?)?)),
            "importparks.park_facts" => {
                let facts = importer::park_facts(&bytes(call, "data")?)?;
                answer(json!({"savedName": facts.saved_name, "scenarioName": facts.scenario_name,
                    "mapSize": facts.map_size, "needsObjects": facts.needs_objects}))
            }
            "importparks.import_one" => {
                let mut state = state_from(call.arg("args")?)?;
                let previous = match call.arg("previous")? {
                    Value::Object(m) => m.clone(),
                    Value::Null => Map::new(),
                    _ => return fail("previous: a dict was expected"),
                };
                let record = importer::import_one(
                    &text(call, "path")?,
                    &mut state,
                    Path::new(&text(call, "user_dir")?),
                    Path::new(&text(call, "library")?),
                    &previous,
                    catalogue(&mut shipped),
                )?;
                let mut args = call.args.clone();
                if let Some(slot) = args.get_mut(1) {
                    *slot = state_value(&state)?;
                }
                Ok(Answer { result: rctcall::serde_json::to_value(&record)?, args: Some(args), stdout: String::new() })
            }
            "importparks.name_parks" => {
                let mut records = records_from(call.arg("records")?)?;
                importer::name_parks(&mut records, catalogue(&mut shipped))?;
                let args = vec![rctcall::serde_json::to_value(&records)?];
                Ok(Answer { result: Value::Null, args: Some(args), stdout: String::new() })
            }
            "importparks.write_playlist" => {
                importer::write_playlist(&text(call, "path")?, &text(call, "name")?, &records_from(call.arg("records")?)?)?;
                answer(Value::Null)
            }
            _ => Err(Failure::Unsupported),
        }
    })
}
