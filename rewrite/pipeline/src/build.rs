//! Building a title sequence: what a build reads before resolving its parks, the cache between builds, and
//! the files it writes.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use parkdata::companions::{self, BuildPark, Library, Written};
use parkdata::profiles::{self, Definitions};
use parkdata::{livefile, pyjson, pytext, userdata};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use spots::jitter::Twister;

use crate::assets::Assets;
use crate::cache::{digest, ParkCache, SignatureContext};
use crate::defaults::{merged_defaults, Layout, Table, TITLES, TITLE_MUSIC};
use crate::edits::{apply_live_edits, edits_path, load_edits, park_key, pinned, slug, Edits};
use crate::error::{Error, Result};
use crate::gallery::{gallery_copy, gallery_folders};
use crate::park::Park;
use crate::playlist::playlist_data;
use crate::props::{apply_props, generation_values, name_of};
use crate::resolve::{resolve_park, Context};
use crate::script::write_script;
use crate::settings::{park_settings, park_settings_profiles, parse_playlist};
use crate::text::truthy;

/// What a build reads before resolving its parks.
pub struct Prepared {
    pub playlist: Table,
    pub base_dir: String,
    pub name: String,
    pub layout: Layout,
    /// The `[views]` options over the defaults, with the command line's over those.
    pub defaults: Table,
    /// The entries in use.
    pub entries: Vec<Table>,
    pub edits: Edits,
    pub park_profiles: Table,
    pub park_plugins: bool,
    pub use_profiles: bool,
    /// The game's live file, unless baked or not wanted.
    pub live: Option<Table>,
}

/// The playlist, its entries in use, edits, profiles and the game's live file (its properties and park order
/// over the TOML, its views, with `use_edits`, over the views file), for a build or a cache check.
pub fn prepare(
    playlist_path: &str,
    use_edits: bool,
    overrides: Option<&Table>,
    use_profiles: bool,
    layout: Option<&str>,
    use_live: bool,
    user_dir: Option<&Path>,
) -> Result<Prepared> {
    let mut playlist = parse_playlist(&parkdata::pytext::read_file(playlist_path)?)?;
    let base_dir = pytext::path_text(Path::new(&pytext::abspath(playlist_path)).parent().unwrap_or(Path::new("")));
    let name = name_of(&playlist, playlist_path)?;
    let live = if use_live { livefile::for_playlist(Path::new(playlist_path), &name, user_dir, false)? } else { None };
    if let Some(live) = &live {
        let props = live.get("props").and_then(Value::as_object).cloned().unwrap_or_default();
        playlist = apply_props(&playlist, &props)?;
    }
    if name.starts_with('*') {
        return Err(Error::value("sequence names starting with '*' are reserved by OpenRCT2"));
    }
    let layout_name = match layout.filter(|l| !l.is_empty()) {
        Some(l) => l.to_owned(),
        None => match playlist.get("layout") {
            None => "plugin".to_owned(),
            Some(v) => v.as_str().map(str::to_owned).unwrap_or_default(),
        },
    };
    let layout = Layout::parse(&layout_name).ok_or_else(|| Error::value(format!("layout must be one of: {}", Layout::NAMES.join(", "))))?;
    let defaults = merged_defaults(playlist.get("views"), overrides);
    let parks: Vec<Value> = match playlist.get("park") {
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return Err(Error::value("park must be a list of tables")),
        None => Vec::new(),
    };
    let mut entries = Vec::new();
    for e in &parks {
        let table = e.as_object().ok_or_else(|| Error::value("a park entry is a table"))?;
        if table.get("use").is_none_or(truthy) {
            entries.push(table.clone());
        }
    }
    if entries.is_empty() {
        return Err(Error::value("playlist has no [[park]] entries in use"));
    }
    let park_scripts = playlist.get("park_scripts").cloned().unwrap_or(json!(true));
    let Value::Bool(park_scripts) = park_scripts else {
        return Err(Error::value("park_scripts must be true or false"));
    };
    if !park_scripts {
        for e in &mut entries {
            e.insert("companions".into(), json!([]));
        }
    }
    let mut edits = Edits::new();
    if use_edits {
        for (k, v) in load_edits(Path::new(&edits_path(playlist_path)))? {
            if pinned(&v)? {
                edits.insert(k, v);
            }
        }
        if let Some(live) = &live {
            let keys: HashSet<String> = parks.iter().filter_map(|e| e.as_object().and_then(|t| park_key(t).ok())).collect();
            edits = apply_live_edits(&edits, live.get("edits").and_then(Value::as_object), &keys)?;
        }
    }
    let mut park_profiles = if use_profiles { profiles::load(&profiles::profile_dir(), true)? } else { Table::new() };
    if use_profiles {
        if let Some(Value::Object(per_park)) = live.as_ref().and_then(|l| l.get("props")).and_then(|p| p.get("parks")) {
            let shared = merged_defaults(playlist.get("views"), None);
            park_profiles = park_settings_profiles(Some(per_park), &shared, &park_profiles)?;
        }
    }
    let park_plugins = match playlist.get("park_plugins") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(Error::value("park_plugins must be true or false")),
    };
    Ok(Prepared { playlist, base_dir, name, layout, defaults, entries, edits, park_profiles, park_plugins, use_profiles, live })
}

fn definitions_value(defs: &Definitions) -> Value {
    let mut spots = Map::new();
    for ((companion, park), list) in &defs.spots {
        let key = format!("({}, {})", crate::text::quoted(companion), crate::text::quoted(park));
        spots.insert(key, Value::Array(list.iter().cloned().map(Value::Object).collect()));
    }
    json!([Value::Object(spots), Value::Object(defs.shows.clone())])
}

/// The companion library of the playlist's parks, and the part of a signature only parks with companion data
/// depend on: the library (the newest version of each) and the profiles' spots and shows.
pub fn companion_context(entries: &[Table], base_dir: &str, park_profiles: &Table) -> Result<(Library, String)> {
    let values: Vec<Value> = entries.iter().cloned().map(Value::Object).collect();
    let library = companions::library(&values, base_dir)?;
    let mut shipped = Map::new();
    for (name, known) in &library {
        let sha = Sha1::digest(known.companion.code.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
        shipped.insert(name.clone(), json!([known.companion.label, sha]));
    }
    let definitions = profiles::definitions(park_profiles)?;
    let hash = digest(&json!({"library": Value::Object(shipped), "definitions": definitions_value(&definitions)}));
    Ok((library, hash))
}

/// The keys of the playlist's parks in use that the next build resolves again (not in the cache); with
/// `detail`, those changed themselves and those changed only by a generator update since they were cached.
pub fn changed_parks(
    playlist_path: &str,
    cache_dir: &Path,
    use_edits: bool,
    use_profiles: bool,
    use_live: bool,
    user_dir: Option<&Path>,
) -> Result<(Vec<String>, Vec<String>)> {
    let prepared = prepare(playlist_path, use_edits, None, use_profiles, None, use_live, user_dir)?;
    if !cache_dir.is_dir() {
        let keys = prepared.entries.iter().map(park_key).collect::<Result<Vec<_>>>()?;
        return Ok((keys, Vec::new()));
    }
    let mut cache = ParkCache::new(cache_dir)?;
    let (_, shared) = companion_context(&prepared.entries, &prepared.base_dir, &prepared.park_profiles)?;
    let context = SignatureContext { edits: &prepared.edits, companions: Some(&shared) };
    let (mut changed, mut updated) = (Vec::new(), Vec::new());
    for e in &prepared.entries {
        let cached = |cache: &mut ParkCache, code: Option<&str>| -> Result<bool> {
            let sig = cache.signature(e, &prepared.base_dir, &context, &prepared.park_profiles, code)?;
            Ok(sig.is_some_and(|s| cache.has(&s)))
        };
        if cached(&mut cache, None)? {
            continue;
        }
        let older = cache.last_code().filter(|last| *last != cache.code()).map(str::to_owned);
        match older {
            Some(last) if cached(&mut cache, Some(&last))? => updated.push(park_key(e)?),
            _ => changed.push(park_key(e)?),
        }
    }
    Ok((changed, updated))
}

/// How a build runs.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    pub playlist_path: &'a str,
    pub out_dir: &'a str,
    /// Seed of `order = "shuffle"`.
    pub seed: Option<i64>,
    pub layout: Option<&'a str>,
    pub use_edits: bool,
    pub overrides: Option<&'a Table>,
    pub use_profiles: bool,
    pub cache_dir: Option<&'a str>,
    pub use_live: bool,
    pub user_dir: Option<&'a Path>,
    /// Leave out a park whose file is missing, instead of failing the build.
    pub skip_missing: bool,
}

impl<'a> Request<'a> {
    pub fn new(playlist_path: &'a str, out_dir: &'a str) -> Request<'a> {
        Request {
            playlist_path,
            out_dir,
            seed: None,
            layout: None,
            use_edits: true,
            overrides: None,
            use_profiles: true,
            cache_dir: None,
            use_live: true,
            user_dir: None,
            skip_missing: false,
        }
    }
}

/// What a build tells of one park, in play order, as it starts and when it is done.
#[derive(Clone, Debug)]
pub struct Progress {
    pub key: String,
    pub name: String,
    /// `pending`, `building`, `cached`, `built`, `failed` or `missing`.
    pub state: &'static str,
    pub warnings: Vec<String>,
    /// The park's companion plugins by name.
    pub companions: Vec<String>,
}

/// A finished build: the folder written and what went into it.
#[derive(Debug)]
pub struct Built {
    pub name: String,
    pub layout: Layout,
    /// `<out>/<name>`: script.txt and a copy of every park.
    pub dir: String,
    pub parks: Vec<Park>,
    /// The playlist for the plugin (the plugin layout only).
    pub playlist: Option<Value>,
    pub title_music: String,
    pub companion_dir: String,
    pub companions: Vec<Written>,
    pub source: String,
    /// What the live file held, when one was applied.
    pub live: Option<Value>,
}

/// The progress callback of a build: `(i, n, park)`.
pub type Hear<'a> = &'a mut dyn FnMut(usize, usize, &Progress);

fn shuffle<T>(items: &mut [T], seed: Option<i64>) {
    let seed = seed.map_or_else(
        || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64),
        i64::unsigned_abs,
    );
    let mut key = vec![seed as u32];
    if seed > u64::from(u32::MAX) {
        key.push((seed >> 32) as u32);
    }
    let mut twister = Twister::seeded(&key);
    for i in (1..items.len()).rev() {
        let n = (i + 1) as u32;
        let bits = 32 - n.leading_zeros();
        let j = loop {
            let r = twister.next_u32() >> (32 - bits);
            if r < n {
                break r as usize;
            }
        };
        items.swap(i, j);
    }
}

fn entry_label(e: &Table) -> String {
    match e.get("name").filter(|n| truthy(n)).and_then(Value::as_str) {
        Some(n) => n.to_owned(),
        None => pytext::basename(e.get("file").and_then(Value::as_str).unwrap_or("")).to_owned(),
    }
}

fn file_of(e: &Table) -> Result<&str> {
    e.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("a park entry needs a file"))
}

fn scores_value(parks: &[Park]) -> Value {
    let view_row = |v: &routes::View| -> Value {
        let table = match v.to_json() {
            Value::Object(t) => t,
            _ => Map::new(),
        };
        let kept: Map<String, Value> = ["x", "y", "z", "rotation", "zoom", "hold", "overview", "why"]
            .iter()
            .filter_map(|k| table.get(*k).map(|x| ((*k).to_owned(), x.clone())))
            .collect();
        Value::Object(kept)
    };
    let entries: Vec<Value> = parks
        .iter()
        .map(|p| {
            let shown = match &p.default_views {
                Some(d) if !d.is_empty() => d,
                _ => &p.views,
            };
            json!({
                "name": p.name,
                "views": shown.iter().map(view_row).collect::<Vec<_>>(),
                "pans": p.pans,
                "route": p.route,
                "animations": p.animations,
                "variants": p.variants.iter().map(|alt| alt.views.iter().map(|v| json!([coordinate(v.x), coordinate(v.y)])).collect::<Vec<_>>()).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"parks": entries})
}

fn coordinate(v: f64) -> Value {
    routes::view::coordinate_value(v)
}

fn write_json(path: &str, value: &Value, indent: Option<usize>) -> Result<()> {
    let text = match indent {
        Some(n) => pyjson::dumps_indent(value, n),
        None => pyjson::dumps(value),
    };
    fs::write(path, text)?;
    Ok(())
}

/// Builds the title sequence: resolves each park of the playlist (from the cache when unchanged), writes
/// `<out>/<name>/` (script.txt and a copy of every park), the playlist and scores files, the companion plugins
/// and `<name>.result.json`. Progress goes to standard error, what the park stage says to `out`.
pub fn build(assets: &Assets, request: &Request, mut hear: Option<Hear>, out: &mut dyn Write) -> Result<Built> {
    let Prepared { playlist, base_dir, name, layout, defaults, mut entries, edits, park_profiles, park_plugins, .. } = prepare(
        request.playlist_path,
        request.use_edits,
        request.overrides,
        request.use_profiles,
        request.layout,
        request.use_live,
        request.user_dir,
    )?;
    let live = livefile::for_playlist(Path::new(request.playlist_path), &name, request.user_dir, false)
        .ok()
        .flatten()
        .filter(|_| request.use_live);
    match playlist.get("order") {
        None => {}
        Some(Value::String(s)) if s == "playlist" => {}
        Some(Value::String(s)) if s == "shuffle" => shuffle(&mut entries, request.seed),
        Some(_) => return Err(Error::value("order must be 'playlist' or 'shuffle'")),
    }
    let mut copies: Vec<Option<String>> = vec![None; entries.len()];
    let mut folders: Option<Vec<PathBuf>> = None;
    for (i, e) in entries.iter_mut().enumerate() {
        if !Path::new(&pytext::join(&base_dir, file_of(e)?)).exists() {
            let folders = folders.get_or_insert_with(|| gallery_folders(&request.user_dir.map_or_else(userdata::openrct2_dir, Path::to_path_buf)));
            let file = file_of(e)?.to_owned();
            if let Some(copy) = gallery_copy(&file, folders) {
                let folder = Path::new(&copy).parent().map(pytext::path_text).unwrap_or_default();
                copies[i] = Some(format!("its file {file} is gone; playing the copy in {folder}"));
                eprintln!("{file}: not found, using the gallery's copy {copy}");
                e.insert("file".into(), json!(copy));
            }
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for e in &entries {
        let file = file_of(e)?;
        if !Path::new(&pytext::join(&base_dir, file)).exists() {
            missing.push(file.to_owned());
        }
    }
    if !missing.is_empty() && !request.skip_missing {
        return Err(Error::value(format!(
            "park file{} not found: {} (relative to {base_dir}). Park files are not part of the repository; the example playlists' parks are downloads from New Element Designs, listed in ExampleParks/README.md",
            if missing.len() > 1 { "s" } else { "" },
            missing.join(", ")
        )));
    }
    let mut present: Vec<Table> = Vec::new();
    for e in &entries {
        let file = file_of(e)?;
        if !missing.iter().any(|m| m == file) {
            present.push(e.clone());
        }
    }
    if present.is_empty() {
        return Err(Error::value(format!("none of the playlist's park files were found (relative to {base_dir})")));
    }
    let total = entries.len();
    let mut report = |i: usize, e: &Table, state: &'static str, park: Option<&Park>| -> Result<()> {
        let Some(hear) = hear.as_mut() else { return Ok(()) };
        let mut names: Vec<String> = Vec::new();
        for c in park.map(|p| p.companions.as_slice()).unwrap_or_default() {
            names.push(companions::metadata(&c.code, &c.label)?.name);
        }
        names.sort();
        names.dedup();
        let progress = Progress {
            key: park_key(e)?,
            name: park.map_or_else(|| entry_label(e), |p| p.name.clone()),
            state,
            warnings: park.map(|p| p.warnings.clone()).unwrap_or_default(),
            companions: names,
        };
        hear(i, total, &progress);
        Ok(())
    };
    for (i, e) in entries.iter().enumerate() {
        if !missing.iter().any(|m| m == file_of(e).unwrap_or("")) {
            report(i, e, "pending", None)?;
        }
    }
    let (library, shared) = companion_context(&present, &base_dir, &park_profiles)?;
    let mut cache = request.cache_dir.map(|d| ParkCache::new(Path::new(d))).transpose()?;
    let signature_context = SignatureContext { edits: &edits, companions: Some(&shared) };
    let mut parks: Vec<Park> = Vec::new();
    let mut reused = 0;
    let context = Context {
        assets,
        base_dir: &base_dir,
        defaults: &defaults,
        layout,
        edits: &edits,
        library: &library,
        park_profiles: &park_profiles,
        park_plugins,
    };
    for (i, e) in entries.iter().enumerate() {
        let label = entry_label(e);
        let file = file_of(e)?;
        if missing.iter().any(|m| m == file) {
            eprintln!("[{}/{total}] {label}: file not found ({file}), left out", i + 1);
            report(i, e, "missing", None)?;
            continue;
        }
        report(i, e, "building", None)?;
        let n = parks.len();
        let signature = match cache.as_mut() {
            Some(c) => c.signature(e, &base_dir, &signature_context, &park_profiles, None)?,
            None => None,
        };
        let cached = match (&cache, &signature) {
            (Some(c), Some(sig)) => c.get(sig),
            _ => None,
        };
        let mut park = match cached {
            Some(mut park) => {
                park.file_name = format!("{:02}-{}.park", n + 1, slug(&park.name, 40));
                reused += 1;
                eprintln!("[{}/{total}] {label} (unchanged)", i + 1);
                report(i, e, "cached", Some(&park))?;
                park
            }
            None => {
                eprintln!("[{}/{total}] {label}", i + 1);
                let mut park = match resolve_park(e, n, &context, out) {
                    Ok(p) => p,
                    Err(err) => {
                        report(i, e, "failed", None)?;
                        return Err(err);
                    }
                };
                if let Some(c) = cache.as_mut() {
                    c.put(e, &base_dir, &signature_context, &park_profiles, &park)?;
                }
                if let Some(note) = &copies[i] {
                    park.warnings.insert(0, note.clone());
                }
                report(i, e, "built", Some(&park))?;
                park
            }
        };
        if let Some(note) = &copies[i] {
            if !park.warnings.contains(note) {
                park.warnings.insert(0, note.clone());
            }
        }
        parks.push(park);
    }
    if cache.is_some() {
        eprintln!("rebuilt {} of {} park(s); {reused} unchanged", parks.len() - reused, parks.len());
    }
    let script = write_script(&mut parks, pytext::basename(request.playlist_path), layout)?;

    let seq_dir = pytext::join(request.out_dir, &name);
    fs::create_dir_all(&seq_dir)?;
    for old in fs::read_dir(&seq_dir)? {
        let old = old?.file_name().to_string_lossy().into_owned();
        if old.to_lowercase().ends_with(".park") || old == "script.txt" {
            fs::remove_file(pytext::join(&seq_dir, &old))?;
        }
    }
    for park in &parks {
        fs::write(pytext::join(&seq_dir, &park.file_name), &park.data)?;
    }
    fs::write(pytext::join(&seq_dir, "script.txt"), script)?;
    let titles = match playlist.get("titles") {
        None => None,
        Some(Value::String(t)) if TITLES.contains(&t.as_str()) => Some(t.as_str()),
        Some(_) => return Err(Error::value(format!("titles must be one of: {}", TITLES.join(", ")))),
    };
    let playlist_file = format!("{seq_dir}.playlist.json");
    let data = if layout == Layout::Plugin {
        let mut data = playlist_data(&name, &parks, defaults.get("window"), Some(&defaults), titles)?;
        let table = data.as_object_mut().ok_or_else(|| Error::value("a playlist is a table"))?;
        table.insert("generation".into(), generation_values(&defaults, &playlist)?);
        let events = defaults.get("events").is_some_and(truthy);
        let shared_settings = park_settings(&defaults, None, &HashSet::new(), "", (0, 0), Some(true), Some(events), None)?;
        let kept: Map<String, Value> = shared_settings
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| !["profile", "savedName", "mapSize", "adjusted", "locked"].contains(&k.as_str()))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        table.insert("parkDefaults".into(), Value::Object(kept));
        let mut unused = Vec::new();
        for e in playlist.get("park").and_then(Value::as_array).into_iter().flatten() {
            let e = e.as_object().ok_or_else(|| Error::value("a park entry is a table"))?;
            if e.get("use").is_none_or(truthy) {
                continue;
            }
            let file = file_of(e)?;
            let member = e.get("member").filter(|m| truthy(m)).and_then(Value::as_str).unwrap_or("");
            let ident = format!("{}|{member}", pytext::abspath(&pytext::join(&base_dir, file)));
            let saved = cache.as_ref().and_then(|c| c.names.get(&ident)).and_then(|k| k.get("savedName")).filter(|s| truthy(s)).and_then(Value::as_str);
            let shown = match e.get("name").filter(|n| truthy(n)).and_then(Value::as_str).or(saved) {
                Some(n) => n.to_owned(),
                None => pytext::splitext(pytext::basename(file)).0.to_owned(),
            };
            unused.push(json!({"key": park_key(e)?, "name": shown}));
        }
        if !unused.is_empty() {
            table.insert("unused".into(), Value::Array(unused));
        }
        write_json(&playlist_file, &data, Some(1))?;
        Some(data)
    } else {
        if Path::new(&playlist_file).exists() {
            fs::remove_file(&playlist_file)?;
        }
        None
    };
    write_json(&format!("{seq_dir}.scores.json"), &scores_value(&parks), Some(1))?;
    let companion_dir = format!("{seq_dir}.companions");
    let build_parks: Vec<BuildPark> = parks
        .iter()
        .map(|p| BuildPark {
            companions: p.companions.clone(),
            saved_name: p.saved_name.clone(),
            map_size: [json!(p.map_size.0), json!(p.map_size.1)],
            companion_settings: p.companion_settings.as_object().cloned().unwrap_or_default(),
            companion_camera: p.companion_camera,
        })
        .collect();
    let host_file = parkdata::root::project_root().map(|r| r.join("tools/../plugin/dist/companion-host.js")).unwrap_or_default();
    let debug = playlist.get("companion_debug").is_some_and(truthy);
    let written = companions::build(&assets.definitions, &build_parks, Path::new(&companion_dir), debug, &host_file)?;
    let title_music = match playlist.get("title_music") {
        None => "keep".to_owned(),
        Some(Value::String(t)) if TITLE_MUSIC.contains(&t.as_str()) => t.clone(),
        Some(_) => return Err(Error::value(format!("title_music must be one of: {}", TITLE_MUSIC.join(", ")))),
    };
    let source = pytext::abspath(request.playlist_path);
    let written_value: Vec<Value> = written.iter().map(|w| json!([w.file, w.meta.to_value(), w.parks])).collect();
    let result = json!({"name": name, "layout": layout.name(), "playlist": data, "titleMusic": title_music, "companions": written_value, "source": source});
    write_json(&format!("{seq_dir}.result.json"), &result, None)?;
    Ok(Built {
        name,
        layout,
        dir: seq_dir,
        parks,
        playlist: data,
        title_music,
        companion_dir,
        companions: written,
        source,
        live: live.as_ref().map(livefile::summary).transpose()?,
    })
}

/// A build written earlier (`<out>/<name>.result.json`), as the install takes it.
pub fn load_built(result_path: &str) -> Result<Value> {
    let mut result: Value = serde_json::from_slice(&parkdata::pytext::read_file(result_path)?)?;
    let name = result.get("name").and_then(Value::as_str).ok_or_else(|| Error::value("a result has a name"))?.to_owned();
    let folder = Path::new(&pytext::abspath(result_path)).parent().map(pytext::path_text).unwrap_or_default();
    let dir = pytext::join(&folder, &name);
    let table = result.as_object_mut().ok_or_else(|| Error::value("a result is a table"))?;
    table.insert("dir".into(), json!(dir));
    table.insert("companionDir".into(), json!(format!("{dir}.companions")));
    if !Path::new(&dir).is_dir() {
        return Err(Error::value(format!("the built sequence {dir} is missing; build again")));
    }
    Ok(result)
}
