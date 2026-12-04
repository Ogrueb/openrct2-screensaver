#![forbid(unsafe_code)]
//! The check's call driver: maps the Python function names of the user-folder, profile, companion,
//! catalogue and park-naming modules onto the `parkdata` library.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use parkdata::companions::{self, BuildPark, Companion, Library, LibraryEntry, Meta, SpotQuery, Track};
use parkdata::nedesigns::{self, Catalogue, Park};
use parkdata::profiles::{self, Definitions, Table};
use parkdata::{livefile, parkinfo, pyval, root, userdata};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use serde_json::{json, Value};

type Reply = Result<Answer, Failure>;

fn fail<T>(text: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Raised(text.into()))
}

/// A tagged value as plain JSON: tuples and sets become lists, dicts with string keys objects.
fn plain(v: &Value) -> Value {
    if let Some(items) = tagged::items(v).filter(|_| tagged::is_tagged(v)) {
        return Value::Array(items.iter().map(plain).collect());
    }
    if let Some(f) = tagged::float(v).filter(|_| tagged::is_tagged(v)) {
        return pyval::float_value(f);
    }
    if tagged::is_tagged(v) {
        if let Some(pairs) = tagged::pairs(v) {
            if pairs.iter().all(|(k, _)| k.is_string()) {
                return Value::Object(pairs.into_iter().map(|(k, x)| (k.as_str().unwrap_or("").to_owned(), plain(x))).collect());
            }
        }
        return v.clone();
    }
    match v {
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), plain(x))).collect()),
        other => other.clone(),
    }
}

fn string(v: &Value) -> Result<String, Failure> {
    match tagged::text(v) {
        Some(s) => Ok(s.to_owned()),
        None => fail("a string was expected"),
    }
}

fn opt_string(v: &Value) -> Result<Option<String>, Failure> {
    if v.is_null() {
        Ok(None)
    } else {
        string(v).map(Some)
    }
}

fn path_of(v: &Value) -> Result<PathBuf, Failure> {
    Ok(PathBuf::from(string(v)?))
}

fn opt_path(v: &Value) -> Result<Option<PathBuf>, Failure> {
    Ok(opt_string(v)?.map(PathBuf::from))
}

fn table(v: &Value) -> Result<Table, Failure> {
    match plain(v) {
        Value::Object(m) => Ok(m),
        _ => fail("a dict was expected"),
    }
}

fn list(v: &Value) -> Result<Vec<Value>, Failure> {
    match tagged::items(v) {
        Some(items) => Ok(items.iter().map(plain).collect()),
        None => fail("a list was expected"),
    }
}

fn texts(v: &Value) -> Result<Vec<String>, Failure> {
    list(v)?.iter().map(string).collect()
}

fn text(p: &Path) -> Value {
    Value::String(userdata::text(p))
}

fn tuple(items: Vec<Value>) -> Value {
    tagged::tuple(items)
}

fn optional(v: Option<Value>) -> Value {
    v.unwrap_or(Value::Null)
}

fn track(v: &Value) -> Result<Option<Track>, Failure> {
    if v.is_null() {
        return Ok(None);
    }
    let mut out = HashSet::new();
    for t in list(v)? {
        match t.as_array().map(Vec::as_slice) {
            Some([x, y, r]) => match (pyval::as_key_int(x), pyval::as_key_int(y), pyval::as_key_int(r)) {
                (Some(x), Some(y), Some(r)) => {
                    out.insert((x, y, r));
                }
                _ => return fail("track entries are integers"),
            },
            _ => return fail("track entries are triples"),
        }
    }
    Ok(Some(out))
}

fn companion(v: &Value) -> Result<Companion, Failure> {
    match list(v)?.as_slice() {
        [label, code] => Ok(Companion { label: string(label)?, code: string(code)? }),
        _ => fail("a companion is (label, code)"),
    }
}

fn companion_list(v: &Value) -> Result<Vec<Companion>, Failure> {
    list(v)?.iter().map(companion).collect()
}

fn companion_value(c: &Companion) -> Value {
    tuple(vec![json!(c.label), json!(c.code)])
}

fn meta_of(v: &Value) -> Meta {
    let get = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
    Meta {
        name: get("name").as_str().unwrap_or("").to_owned(),
        version: get("version").as_str().unwrap_or("").to_owned(),
        kind: get("type").as_str().map(str::to_owned),
        target_api_version: get("targetApiVersion").as_i64(),
    }
}

fn library_of(v: &Value) -> Result<Library, Failure> {
    let mut out = Library::new();
    for (name, entry) in table(v)? {
        match entry.as_array().map(Vec::as_slice) {
            Some([label, code, meta]) => {
                out.insert(
                    name,
                    LibraryEntry { companion: Companion { label: string(label)?, code: string(code)? }, meta: meta_of(meta) },
                );
            }
            _ => return fail("a library entry is (label, code, meta)"),
        }
    }
    Ok(out)
}

fn spots_value(spots: Vec<Table>) -> Value {
    Value::Array(spots.into_iter().map(Value::Object).collect())
}

fn spot_list(v: &Value) -> Result<Vec<Table>, Failure> {
    list(v)?
        .into_iter()
        .map(|s| match s {
            Value::Object(m) => Ok(m),
            _ => fail("a spot is a dict"),
        })
        .collect()
}

fn tiles_value(tiles: Vec<(i64, i64)>) -> Value {
    Value::Array(tiles.into_iter().map(|(x, y)| json!([x, y])).collect())
}

fn entry_value(e: Table) -> Value {
    Value::Object(e)
}

fn build_park(v: &Value) -> Result<BuildPark, Failure> {
    let p = table(v)?;
    let size = match p.get("mapSize") {
        Some(Value::Array(a)) if a.len() >= 2 => [a[0].clone(), a[1].clone()],
        _ => return fail("mapSize"),
    };
    Ok(BuildPark {
        companions: companion_list(p.get("companions").unwrap_or(&Value::Null))?,
        saved_name: string(p.get("savedName").unwrap_or(&Value::Null))?,
        map_size: size,
        companion_settings: match p.get("companionSettings") {
            Some(Value::Object(m)) => m.clone(),
            None => Table::new(),
            Some(_) => return fail("companionSettings"),
        },
        companion_camera: match p.get("companionCamera") {
            Some(c) => pyval::truthy(c),
            None => return fail("companionCamera"),
        },
    })
}

struct State {
    catalogue: Catalogue,
    definitions: Option<Definitions>,
}

impl State {
    fn definitions(&mut self) -> Result<&Definitions, Failure> {
        if self.definitions.is_none() {
            let loaded = profiles::load(&profiles::profile_dir(), true)?;
            self.definitions = Some(profiles::definitions(&loaded)?);
        }
        Ok(self.definitions.get_or_insert_with(Definitions::default))
    }
}

fn handle(state: &mut State, call: &Call) -> Reply {
    let a = |name: &str| call.arg(name);
    let value = |v: Value| Ok(Answer::of(v));
    match call.func.as_str() {
        "userdata.openrct2_dir" => value(text(&userdata::openrct2_dir())),
        "userdata.home" => value(text(&userdata::home())),
        "userdata.playlists" => value(text(&userdata::playlists())),
        "userdata.parks" => value(text(&userdata::parks())),
        "userdata.clear_build" => {
            userdata::clear_build(&path_of(a("folder")?)?);
            value(Value::Null)
        }
        "livefile.folder" => value(text(&livefile::folder(opt_path(a("user_dir")?)?.as_deref()))),
        "livefile.file_name" => value(json!(livefile::file_name(&string(a("sequence")?)?))),
        "livefile.path" => value(text(&livefile::path(&string(a("sequence")?)?, opt_path(a("user_dir")?)?.as_deref()))),
        "livefile.baked_path" => {
            value(text(&livefile::baked_path(&string(a("sequence")?)?, opt_path(a("user_dir")?)?.as_deref())))
        }
        "livefile.read" => value(optional(livefile::read(&path_of(a("file_path")?)?).map(Value::Object))),
        "livefile.baked_until" => {
            value(tagged::float_value(livefile::baked_until(&string(a("sequence")?)?, opt_path(a("user_dir")?)?.as_deref())))
        }
        "livefile.mark_baked" => {
            let how = match a("how")? {
                Value::Null => "bake".to_owned(),
                v => string(v)?,
            };
            livefile::mark_baked(&table(a("live")?)?, opt_path(a("user_dir")?)?.as_deref(), &how)?;
            value(Value::Null)
        }
        "livefile.same_file" => value(json!(livefile::same_file(&path_of(a("a")?)?, &path_of(a("b")?)?))),
        "livefile.for_playlist" => {
            let found = livefile::for_playlist(
                &path_of(a("playlist_path")?)?,
                &string(a("sequence")?)?,
                opt_path(a("user_dir")?)?.as_deref(),
                pyval::truthy(a("include_baked")?),
            )?;
            value(optional(found.map(Value::Object)))
        }
        "livefile.summary" => value(livefile::summary(&table(a("live")?)?)?),
        "livefile.list_all" => {
            let all = livefile::list_all(opt_path(a("user_dir")?)?.as_deref());
            value(Value::Array(all.into_iter().map(|(p, live)| tuple(vec![text(&p), Value::Object(live)])).collect()))
        }
        "profiles.tiles" => value(tiles_value(profiles::tiles(&plain(a("boxes")?))?)),
        "profiles.load" => {
            let loaded = profiles::load(&path_of(a("directory")?)?, pyval::truthy(a("user")?))?;
            value(Value::Object(loaded))
        }
        "profiles.read_folder" => value(Value::Object(profiles::read_folder(&path_of(a("directory")?)?)?)),
        "profiles.definitions" => {
            let defs = profiles::definitions(&table(a("profiles")?)?)?;
            let spots = tagged::dict(
                defs.spots
                    .into_iter()
                    .map(|((c, p), s)| (tuple(vec![json!(c), json!(p)]), spots_value(s)))
                    .collect(),
            );
            value(tuple(vec![spots, Value::Object(defs.shows)]))
        }
        "profiles.find" => {
            let profiles_arg = table(a("profiles")?)?;
            let map_size = list(a("map_size")?)?;
            let found = profiles::find(
                &profiles_arg,
                &plain(a("entry")?),
                &string(a("saved_name")?)?,
                &map_size,
                &opt_string(a("file_name")?)?.unwrap_or_default(),
            )?;
            value(optional(found.cloned()))
        }
        "profiles.companion_settings" => value(profiles::companion_settings(Some(&plain(a("profile")?)).filter(|p| !p.is_null()))?),
        "profiles.apply" => {
            let profile = plain(a("profile")?);
            let merged = profiles::apply(Some(&profile).filter(|p| !p.is_null()), &table(a("entry")?)?, pyval::truthy(a("park_plugins")?))?;
            value(Value::Object(merged))
        }
        "profiles.change_data" => value(Value::Object(profiles::change_data(&table(a("data")?)?, &plain(a("changes")?))?)),
        "profiles.slug" => {
            let limit = pyval::to_int(a("limit")?)?;
            value(json!(profiles::slug(&opt_string(a("text")?)?.unwrap_or_default(), usize::try_from(limit).unwrap_or(0))))
        }
        "profiles.new_stem" => {
            let taken: HashSet<String> = texts(a("taken")?)?.into_iter().collect();
            value(json!(profiles::new_stem(&string(a("saved_name")?)?, &taken)))
        }
        "companions.is_junk" => value(json!(companions::is_junk(&string(a("member")?)?))),
        "companions.find" => {
            let found = companions::find(&plain(a("entry")?), &string(a("base_dir")?)?)?;
            value(Value::Array(found.iter().map(companion_value).collect()))
        }
        "companions.is_utility" => value(json!(companions::is_utility(&string(a("code")?)?, &string(a("label")?)?))),
        "companions.metadata" => value(companions::metadata(&string(a("code")?)?, &string(a("label")?)?)?.to_value()),
        "companions.version_key" => {
            let key = companions::version_key(&string(a("version")?)?)?;
            value(Value::Array(key.into_iter().map(|p| tuple(vec![json!(p.0), json!(p.1), json!(p.2)])).collect()))
        }
        "companions.storage_keys" => {
            let keys = companions::storage_keys(&string(a("code")?)?, &string(a("name")?)?);
            value(tagged::set(keys.into_iter().map(Value::String).collect()))
        }
        "companions.has_data" => value(json!(companions::has_data(&plain(a("value")?)))),
        "companions.advancedtrack_live" => {
            let t = track(a("track")?)?;
            value(json!(companions::advancedtrack_live(&plain(a("ride")?), &plain(a("feature")?), t.as_ref())?))
        }
        "companions.advancedtrack_has_live" => {
            let t = track(a("track")?)?;
            value(json!(companions::advancedtrack_has_live(&plain(a("data")?), t.as_ref())?))
        }
        "companions.library" => {
            let lib = companions::library(&list(a("entries")?)?, &string(a("base_dir")?)?)?;
            value(Value::Object(
                lib.into_iter()
                    .map(|(n, e)| (n, tuple(vec![json!(e.companion.label), json!(e.companion.code), e.meta.to_value()])))
                    .collect(),
            ))
        }
        "companions.complete" => {
            let lib = match a("lib")? {
                Value::Null => Library::new(),
                v => library_of(v)?,
            };
            let t = track(a("track")?)?;
            let done = companions::complete(&companion_list(a("found")?)?, &lib, &plain(a("storage")?), t.as_ref(), &plain(a("entry")?))?;
            value(Value::Array(done.iter().map(companion_value).collect()))
        }
        "companions.show_action" => value(json!(companions::show_action(&string(a("name")?)?))),
        "companions.animator_spots" => value(spots_value(companions::animator_spots(&plain(a("storage")?))?)),
        "companions.advancedtrack_spots" => {
            let t = track(a("track")?)?;
            value(spots_value(companions::advancedtrack_spots(&plain(a("data")?), t.as_ref())?))
        }
        "companions.animationservice_ticks" => {
            value(optional(companions::animationservice_ticks(&plain(a("animation")?))?.map(Value::from)))
        }
        "companions.animationservice_spots" => value(spots_value(companions::animationservice_spots(&plain(a("data")?))?)),
        "companions.levis_delay" => value(json!(companions::levis_delay(&plain(a("frame")?))?)),
        "companions.levis_spots" => value(spots_value(companions::levis_spots(&plain(a("data")?))?)),
        "companions.merge_spots" => {
            let distance = pyval::to_float(a("distance")?)?;
            value(spots_value(companions::merge_spots(&spot_list(a("spots")?)?, distance)?))
        }
        "companions.centre" => {
            let (x, y) = companions::centre(&tile_pairs(a("tiles")?)?)?;
            value(tuple(vec![tagged::float_value(x), tagged::float_value(y)]))
        }
        "companions.animation_spots" => {
            let found = companion_list(a("found")?)?;
            let t = track(a("track")?)?;
            let limit = match a("limit")? {
                Value::Null => None,
                v => Some(pyval::to_int(v)?),
            };
            let report_arg = a("report")?;
            let mut report: Option<Vec<Value>> = match report_arg {
                Value::Null => None,
                v => Some(list(v)?),
            };
            let defs = state.definitions()?.clone();
            let storage = plain(a("storage")?);
            let overrides = plain(a("overrides")?);
            let park_name = string(a("park_name")?)?;
            let query = SpotQuery {
                found: &found,
                storage: &storage,
                park_name: &park_name,
                track: t.as_ref(),
                limit,
                overrides: &overrides,
            };
            let spots = companions::animation_spots(&defs, &query, report.as_mut())?;
            let mut args = call.args.clone();
            if let (Some(report), Some(at)) = (report, call.params.iter().position(|p| p == "report")) {
                args[at] = Value::Array(report);
            }
            Ok(Answer { result: spots_value(spots), args: Some(args), stdout: String::new() })
        }
        "companions.box" => value(json!(companions::tile_box(&tile_pairs(a("tiles")?)?)?)),
        "companions.find_show" => {
            let found = companion_list(a("found")?)?;
            let defs = state.definitions()?;
            value(companions::find_show(defs, &string(a("show")?)?, &found, &string(a("park_name")?)?)?)
        }
        "companions.slug" => value(json!(companions::slug(&string(a("text")?)?))),
        "companions.build" => {
            let parks = list(a("parks")?)?.iter().map(build_park).collect::<Result<Vec<_>, _>>()?;
            let host = root::project_root().map(|r| r.join("tools/../plugin/dist/companion-host.js")).unwrap_or_default();
            let defs = state.definitions()?;
            let written = companions::build(defs, &parks, &path_of(a("out_dir")?)?, pyval::truthy(a("debug")?), &host)?;
            value(Value::Array(
                written
                    .into_iter()
                    .map(|w| tuple(vec![json!(w.file), w.meta.to_value(), json!(w.parks)]))
                    .collect(),
            ))
        }
        "nedesigns.norm" => value(json!(nedesigns::norm(&string(a("s")?)?))),
        "nedesigns.suffixes" => {
            value(tagged::set(nedesigns::suffixes(&string(a("name")?)?).into_iter().map(Value::String).collect()))
        }
        "nedesigns.match" => {
            let found = state.catalogue.match_download(&string(a("download")?)?, opt_string(a("saved_name")?)?.as_deref())?;
            value(optional(found.map(|e| e.to_value())))
        }
        "nedesigns.entry" => {
            let park: Park = serde_json::from_value(plain(a("p")?)).map_err(|e| Failure::Raised(e.to_string()))?;
            value(nedesigns::entry(&park).to_value())
        }
        "parkinfo.fnv1a" => value(tagged::bytes_value(&parkinfo::fnv1a(&tagged::bytes(a("data")?).map_err(Failure::Raised)?))),
        "parkinfo.save" => {
            let data = tagged::bytes(a("data")?).map_err(Failure::Raised)?;
            let mut replace = Vec::new();
            for (k, v) in tagged::pairs(a("replace")?).ok_or_else(|| Failure::Raised("replace".into()))? {
                let id = k.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| Failure::Raised("chunk id".into()))?;
                replace.push((id, tagged::bytes(v).map_err(Failure::Raised)?));
            }
            value(tagged::bytes_value(&parkinfo::save(&data, &replace)?))
        }
        "parkinfo.parkobj_json" => value(parkinfo::parkobj_json(&tagged::bytes(a("blob")?).map_err(Failure::Raised)?)?),
        "parkinfo.is_junk" => value(json!(parkinfo::is_junk(&string(a("member")?)?))),
        "parkinfo.latest" => {
            let members = list(a("files")?)?
                .iter()
                .map(|f| match f.as_array().map(Vec::as_slice) {
                    Some([n, s, m]) => Ok(parkinfo::Member {
                        name: string(n)?,
                        size: s.as_u64().ok_or_else(|| Failure::Raised("size".into()))?,
                        modified: pyval::to_float(m)?,
                    }),
                    _ => fail("a file is (name, size, time)"),
                })
                .collect::<Result<Vec<_>, Failure>>()?;
            let refs: Vec<&parkinfo::Member> = members.iter().collect();
            let best = parkinfo::latest(&refs)?;
            value(tuple(vec![json!(best.name), json!(best.size), pyval::float_value(best.modified)]))
        }
        "parkinfo.read_park_bytes" => {
            let (name, bytes) = parkinfo::read_park_bytes(&string(a("path")?)?, opt_string(a("member")?)?.as_deref())?;
            value(tuple(vec![json!(name), tagged::bytes_value(&bytes)]))
        }
        "parkinfo.clean_name" => value(json!(parkinfo::clean_name(&string(a("name")?)?))),
        "parkinfo.is_placeholder" => value(json!(parkinfo::is_placeholder(&string(a("name")?)?))),
        "parkinfo.alnum" => value(json!(parkinfo::alnum(&string(a("text")?)?))),
        "parkinfo.slug_parts" => {
            let (authors, title) = parkinfo::slug_parts(&string(a("path")?)?, opt_string(a("park_file")?)?.as_deref());
            value(tuple(vec![authors.map_or(Value::Null, |a| json!(a)), json!(title)]))
        }
        "parkinfo.title_case" => value(json!(parkinfo::title_case(&string(a("text")?)?))),
        "parkinfo.archive_title" => {
            value(json!(parkinfo::archive_title(&string(a("path")?)?, opt_string(a("park_file")?)?.as_deref())))
        }
        "parkinfo.icon_title" => value(optional(parkinfo::icon_title(&texts(a("names")?)?).map(Value::String))),
        "parkinfo.fallback_name" => {
            let names = match a("names")? {
                Value::Null => None,
                v => Some(texts(v)?),
            };
            let (name, from) = parkinfo::fallback_name(&string(a("path")?)?, opt_string(a("park_file")?)?.as_deref(), names.as_deref())?;
            value(tuple(vec![json!(name), json!(from)]))
        }
        "parkinfo.download_authors" => {
            let authors = parkinfo::download_authors(
                &state.catalogue,
                &string(a("path")?)?,
                opt_string(a("park_file")?)?.as_deref(),
                opt_string(a("saved")?)?.as_deref(),
            )?;
            value(json!(authors))
        }
        "parkinfo.display_name" => {
            let names = match a("names")? {
                Value::Null => None,
                v => Some(texts(v)?),
            };
            let (name, from) = parkinfo::display_name(
                &state.catalogue,
                &string(a("saved")?)?,
                &string(a("path")?)?,
                opt_string(a("park_file")?)?.as_deref(),
                names.as_deref(),
            )?;
            value(tuple(vec![json!(name), json!(from)]))
        }
        "parkinfo.park_entry" => {
            let (entry, reason) = parkinfo::park_entry(&state.catalogue, &string(a("path")?)?)?;
            value(tuple(vec![optional(entry.map(entry_value)), optional(reason.map(Value::String))]))
        }
        "parkinfo.scan_folder" => {
            let (entries, reasons) = parkinfo::scan_folder(&state.catalogue, &string(a("folder")?)?)?;
            value(tuple(vec![Value::Array(entries.into_iter().map(entry_value).collect()), json!(reasons)]))
        }
        _ => Err(Failure::Unsupported),
    }
}

fn tile_pairs(v: &Value) -> Result<Vec<(i64, i64)>, Failure> {
    list(v)?
        .iter()
        .map(|t| match t.as_array().map(Vec::as_slice) {
            Some([x, y]) => match (pyval::as_key_int(x), pyval::as_key_int(y)) {
                (Some(x), Some(y)) => Ok((x, y)),
                _ => fail("a tile is two integers"),
            },
            _ => fail("a tile is a pair"),
        })
        .collect()
}

fn main() -> std::io::Result<()> {
    let mut state = State { catalogue: Catalogue::shipped(), definitions: None };
    rctcall::serve("parkdata", |call| handle(&mut state, call))
}
