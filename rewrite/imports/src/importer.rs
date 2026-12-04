//! Importing park downloads (zips or folders) into a park library with a playlist.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use indexmap::IndexMap;
use parkdata::nedesigns::Catalogue;
use parkdata::parkinfo::{self, Archive, LEGACY_EXTENSIONS};
use parkdata::pytext;
use parkdata::pyval;
use parkread::park::{read_object_table, read_packed_objects, read_park_section, read_scenario_section, ParkFile};
use parkread::park::{ObjectRef, ParkError};
use serde_json::Value;

use crate::convert::convert;
use crate::error::{Error, Result};
use crate::owners::{self, Installed, Owners};
use crate::paths::{default_user_dir, sha256_hex};
use crate::pretty::json_indent1;
use crate::record::{Kind, Record};

const SHIPPED_PREFIXES: [&str; 10] =
    ["rct1.", "rct1aa.", "rct1ll.", "rct1beta.", "rct2.", "rct2ww.", "rct2tt.", "openrct2.", "official.", "toonies."];
const ZSTD: u32 = 2;
pub const DEFAULT_PLAYLIST_NAME: &str = "RCT Screensaver Imported";

fn ends_with_any(name: &str, extensions: &[&str]) -> bool {
    let low = name.to_lowercase();
    extensions.iter().any(|e| low.ends_with(e))
}

fn is_save(name: &str) -> bool {
    name.to_lowercase().ends_with(".park") || ends_with_any(name, &LEGACY_EXTENSIONS)
}

fn is_zip_name(name: &str) -> bool {
    name.to_lowercase().ends_with(".zip")
}

/// The downloads named on the command line, folders of downloads expanded.
pub fn downloads(paths: &[String], each: bool) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        let path = pytext::abspath(path);
        if !Path::new(&path).is_dir() {
            out.push(path);
            continue;
        }
        let mut entries: Vec<String> = Vec::new();
        for e in fs::read_dir(&path)? {
            let name = e?.file_name().to_string_lossy().into_owned();
            if !parkinfo::is_junk(&name) {
                entries.push(pytext::join(&path, &name));
            }
        }
        entries.sort();
        let files: Vec<&String> = entries.iter().filter(|e| Path::new(e.as_str()).is_file()).collect();
        let saves: Vec<&String> = files.iter().copied().filter(|e| is_save(e)).collect();
        let objects = files.iter().any(|e| ends_with_any(e, &owners::OBJECT_EXTENSIONS));
        let loose = saves.len() > 1 && !objects;
        if each || loose || entries.iter().any(|e| is_zip_name(e)) {
            out.extend(
                entries
                    .iter()
                    .filter(|e| Path::new(e.as_str()).is_dir() || is_zip_name(e) || saves.contains(e))
                    .cloned(),
            );
        } else {
            out.push(path);
        }
    }
    // A download named again later replaces the earlier; names compare by letters and digits only.
    let mut by_name: IndexMap<String, String> = IndexMap::new();
    for path in out {
        let key = parkinfo::alnum(&download_name(&path));
        by_name.shift_remove(&key);
        by_name.insert(key, path);
    }
    let mut result: Vec<String> = by_name.into_values().collect();
    result.sort_by_key(|p| download_name(p));
    Ok(result)
}

pub fn download_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let base = pytext::basename(trimmed);
    if Path::new(path).is_dir() {
        base.to_owned()
    } else {
        pytext::splitext(base).0.to_owned()
    }
}

/// A file name made of word characters, dots, dashes and brackets (ASCII only), else `park`.
pub fn file_slug(name: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '[' | ']') {
            if gap {
                out.push('_');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    if gap {
        out.push('_');
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "park".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// A park gzip-compressed if it was saved with zstd (which Python before 3.14 reads slowly).
pub fn gzipped(data: &[u8]) -> Result<Vec<u8>> {
    let field = data.get(24..28).ok_or(Error::Park(ParkError::Truncated))?;
    if u32::from_le_bytes([field[0], field[1], field[2], field[3]]) == ZSTD {
        Ok(parkinfo::save(data, &[])?)
    } else {
        Ok(data.to_vec())
    }
}

/// What a park says about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct ParkFacts {
    pub saved_name: String,
    pub scenario_name: String,
    pub map_size: [u32; 2],
    /// JSON objects it uses but neither packs nor ships: OpenRCT2 must find them installed.
    pub needs_objects: Vec<String>,
}

pub fn park_facts(data: &[u8]) -> Result<ParkFacts> {
    let file = ParkFile::parse(data)?;
    let missing = |id: u32| Error::value(format!("park has no chunk {id:#x}"));
    let saved_name = read_park_section(file.chunk(6).ok_or_else(|| missing(6))?, file.header.target)?.name;
    let scenario_name = match file.chunk(3) {
        Some(c) => read_scenario_section(c)?.scenario_name,
        None => String::new(),
    };
    let mut tiles = file.chunk(0x30).ok_or_else(|| missing(0x30))?;
    let map_size = [tiles.u32()?, tiles.u32()?];
    let used = read_object_table(file.chunk(2).ok_or_else(|| missing(2))?)?;
    let packed: BTreeSet<String> = match file.chunk(0x80) {
        Some(c) => read_packed_objects(c)?.into_iter().map(|p| p.1).collect(),
        None => BTreeSet::new(),
    };
    let needed: BTreeSet<String> = used
        .0
        .iter()
        .flat_map(|(_, entries)| entries.iter())
        .filter_map(|e| match e {
            ObjectRef::Json { identifier, .. } => Some(identifier.clone()),
            ObjectRef::Dat { .. } => None,
        })
        .filter(|id| !SHIPPED_PREFIXES.iter().any(|p| id.starts_with(p)) && !packed.contains(id))
        .collect();
    Ok(ParkFacts { saved_name, scenario_name, map_size, needs_objects: needed.into_iter().collect() })
}

/// sha256 of every park in the downloads under `dirs`, with where it came from.
pub fn known_hashes(dirs: &[String]) -> Result<IndexMap<String, String>> {
    let mut hashes = IndexMap::new();
    for d in dirs {
        for path in downloads(std::slice::from_ref(d), false)? {
            let archive = Archive::open(&path)?;
            for member in archive.parks()? {
                let hash = sha256_hex(&archive.read(&member.name)?);
                hashes.insert(hash, format!("{}/{}", pytext::basename(&path), member.name));
            }
        }
    }
    Ok(hashes)
}

/// The state one import carries across its downloads.
#[derive(Debug, Clone, Default)]
pub struct ImportState {
    pub openrct2: Option<String>,
    pub force: bool,
    /// sha256 of parks to skip, with where they are from.
    pub known: IndexMap<String, String>,
    pub owners: Owners,
    pub claimed: BTreeSet<String>,
    pub installed: Installed,
}

/// Imports one download into `library`; `previous` holds the earlier import's records by folder name.
pub fn import_one(
    path: &str,
    state: &mut ImportState,
    user_dir: &Path,
    library: &Path,
    previous: &serde_json::Map<String, Value>,
    catalogue: &Catalogue,
) -> Result<Record> {
    let folder = download_name(path);
    let stem = file_slug(&folder);
    let archive = Archive::open(path)?;
    let mut parks: Vec<(Kind, String, u64, f64)> = Vec::new();
    for m in archive.parks()? {
        parks.push((Kind::Park, m.name.clone(), m.size, m.modified));
    }
    for m in archive.legacy()? {
        parks.push((Kind::Legacy, m.name.clone(), m.size, m.modified));
    }
    let mut record = Record::new(path.to_owned(), folder.clone());
    if parks.is_empty() {
        record.warnings.push("no park in this download".to_owned());
        return Ok(record);
    }
    // The latest, then the largest park wins; if it cannot be converted the next one does.
    parks.sort_by(|a, b| (b.3, b.2).partial_cmp(&(a.3, a.2)).unwrap_or(std::cmp::Ordering::Equal));
    record.objects = Some(None);
    let out_file = library.join(format!("{stem}.park"));
    let mut done: Option<(Kind, String, Vec<u8>)> = None;
    for (i, (kind, member, _, _)) in parks.iter().enumerate() {
        record.member = Some(member.clone());
        record.kind = Some(*kind);
        record.others = Some(parks.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, p)| p.1.clone()).collect());
        let raw = archive.read(member)?;
        let sha = sha256_hex(&raw);
        record.sha256 = Some(sha.clone());
        if let Some(from) = state.known.get(&sha) {
            record.skipped = Some(format!("same park as {from}"));
            return Ok(record);
        }
        if record.objects == Some(None) {
            let installed = owners::install_objects(
                &archive,
                user_dir,
                &mut state.installed,
                &mut state.owners,
                &mut state.claimed,
            )?;
            record.objects = Some(Some(installed));
        }
        let old = previous.get(&folder);
        let unchanged = !state.force
            && old.is_some_and(|o| {
                pyval::truthy(o)
                    && o.get("sha256").and_then(Value::as_str) == Some(sha.as_str())
                    && o.get("file").is_some_and(pyval::truthy)
            })
            && out_file.exists();
        if unchanged {
            done = Some((*kind, member.clone(), fs::read(&out_file)?));
            break;
        }
        let mut bytes = raw;
        if *kind == Kind::Legacy {
            let Some(exe) = state.openrct2.as_deref().filter(|e| !e.is_empty()) else {
                record.warnings.push(format!("RCT save {member} needs --openrct2 to be converted"));
                continue;
            };
            match convert(exe, &bytes, pytext::splitext(member).1) {
                Ok(b) => bytes = b,
                Err(e) => {
                    record.warnings.push(format!("{member}: {e}"));
                    continue;
                }
            }
        }
        let data = gzipped(&bytes)?;
        fs::write(&out_file, &data)?;
        done = Some((*kind, member.clone(), data));
        break;
    }
    let Some((kind, member, data)) = done else {
        return Ok(record);
    };
    record.file = Some(out_file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    if kind == Kind::Legacy {
        let ext = pytext::splitext(&member).1.to_uppercase();
        record.notes.push(format!("converted from {}", ext.trim_start_matches('.')));
    } else if !member.to_lowercase().ends_with(".park") {
        record.notes.push(format!("{} is a .park file", pytext::basename(&member)));
    }
    let facts = park_facts(&data)?;
    record.saved_name = Some(facts.saved_name.clone());
    record.scenario_name = Some(facts.scenario_name);
    record.map_size = Some(facts.map_size);
    let loose: Vec<Option<&str>> = record.object_list().iter().map(|o| o.id.as_deref()).collect();
    let missing: Vec<&String> = facts.needs_objects.iter().filter(|i| !loose.contains(&Some(i.as_str()))).collect();
    if !missing.is_empty() {
        let list: Vec<&str> = missing.iter().map(|s| s.as_str()).collect();
        record.warnings.push(format!(
            "uses objects it doesn't pack or ship (must be installed): {}",
            list.join(", ")
        ));
    }
    record.needs_objects = Some(facts.needs_objects);

    let mut companions = Vec::new();
    for f in archive.files.iter().filter(|f| f.name.to_lowercase().ends_with(".js")) {
        let base = pytext::basename(&f.name);
        let dest = library.join(&stem).join(base);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, archive.read(&f.name)?)?;
        companions.push(format!("{stem}/{base}"));
    }
    record.companions = Some(companions);
    let authors = parkinfo::download_authors(catalogue, &folder, Some(&member), record.saved_name.as_deref())?;
    // A bare RCT save (no download around it) has no builders to find: noted so builds don't warn.
    let bare = kind == Kind::Legacy && Path::new(path).is_file() && !is_zip_file(path);
    record.no_authors = Some(authors.is_empty() && bare);
    record.authors = Some(authors);
    record.names = Some(archive.files.iter().map(|f| f.name.clone()).collect());
    Ok(record)
}

fn is_zip_file(path: &str) -> bool {
    fs::File::open(path).ok().is_some_and(|f| zip::ZipArchive::new(f).is_ok())
}

/// Gives each imported park its shown name.
pub fn name_parks(records: &mut [Record], catalogue: &Catalogue) -> Result<()> {
    let key = |name: &str| parkinfo::clean_name(name).to_lowercase();
    let mut counts: IndexMap<String, usize> = IndexMap::new();
    for r in records.iter() {
        if let Some(saved) = &r.saved_name {
            *counts.entry(key(saved)).or_insert(0) += 1;
        }
    }
    for r in records.iter_mut() {
        let names = r.names.take().unwrap_or_default();
        let Some(saved) = r.saved_name.clone() else { continue };
        let member = r.member.clone().ok_or_else(|| Error::value("record without a member"))?;
        let (mut name, mut source) = {
            let (n, s) = parkinfo::display_name(catalogue, &saved, &r.folder, Some(&member), Some(&names))?;
            (n, s.to_owned())
        };
        if source == "saved name" && counts.get(&key(&saved)).copied().unwrap_or(0) > 1 {
            let (n, s) = parkinfo::fallback_name(&r.folder, Some(&member), Some(&names))?;
            name = n;
            source = format!("{s}, saved name shared");
        }
        r.name = Some(name);
        r.name_source = Some(source);
    }
    Ok(())
}

/// A text as a TOML basic string (the quoting JSON uses, non-ASCII kept).
pub fn toml_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

fn strip_controls(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}')).collect()
}

pub fn playlist_text(path: &str, name: &str, records: &[Record]) -> Result<String> {
    let need = |v: &Option<String>, what: &str| v.clone().ok_or_else(|| Error::value(format!("record without {what}")));
    let mut lines: Vec<String> = vec![
        "# Parks imported by tools/importparks.py. Each import rewrites this file: copy it to edit.".to_owned(),
        "# Build and install it (close OpenRCT2 first) with:".to_owned(),
        format!("#   python tools/mksequence.py \"{path}\" --install"),
        format!("name = {}", toml_string(name)),
        "order = \"playlist\"".to_owned(),
        "layout = \"plugin\"".to_owned(),
    ];
    for r in records {
        let Some(file) = &r.file else { continue };
        let member = need(&r.member, "a member")?;
        let notes = if r.notes.is_empty() { String::new() } else { format!(" ({})", r.notes.join(", ")) };
        lines.push(String::new());
        lines.push("[[park]]".to_owned());
        lines.push(format!("# {}: {}{}", r.folder, member, notes));
        let source = need(&r.name_source, "a name source")?;
        if source != "saved name" {
            let saved = need(&r.saved_name, "a saved name")?;
            lines.push(format!("# name from the {source}; saved as {}", toml_string(&saved)));
        }
        let others = r.others.clone().unwrap_or_default();
        if !others.is_empty() {
            lines.push(format!("# also in the download: {}", others.join(", ")));
        }
        let objects = r.object_list();
        if !objects.is_empty() {
            let files: Vec<&str> = objects.iter().map(|o| o.file.as_str()).collect();
            lines.push(format!("# loose objects (installed once each): {}", files.join(", ")));
        }
        lines.extend(r.warnings.iter().map(|w| format!("# warning: {}", strip_controls(w))));
        lines.push(format!("file = {}", toml_string(file)));
        lines.push(format!("name = {}", toml_string(&need(&r.name, "a name")?)));
        let authors = r.authors.clone().unwrap_or_default();
        if !authors.is_empty() {
            lines.push(format!("author = {}", toml_string(&authors.join(", "))));
        } else if r.no_authors == Some(true) {
            lines.push("author = false  # an RCT save: no builders to credit".to_owned());
        }
        let companions = r.companions.clone().unwrap_or_default();
        if !companions.is_empty() {
            let quoted: Vec<String> = companions.iter().map(|c| toml_string(c)).collect();
            lines.push(format!("companions = [{}]", quoted.join(", ")));
        }
    }
    Ok(lines.join("\n") + "\n")
}

pub fn write_playlist(path: &str, name: &str, records: &[Record]) -> Result<()> {
    fs::write(path, playlist_text(path, name, records)?)?;
    Ok(())
}

/// What `run` is asked to do.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub paths: Vec<String>,
    pub out: String,
    pub openrct2: Option<String>,
    pub user_dir: Option<String>,
    pub each: bool,
    pub skip_known: Vec<String>,
    pub name: String,
    pub force: bool,
}

impl RunOptions {
    pub fn new(paths: Vec<String>, out: String) -> Self {
        RunOptions {
            paths,
            out,
            openrct2: None,
            user_dir: None,
            each: false,
            skip_known: Vec::new(),
            name: DEFAULT_PLAYLIST_NAME.to_owned(),
            force: false,
        }
    }
}

/// What `run` made.
#[derive(Debug)]
pub struct RunResult {
    pub playlist: String,
    pub records: Vec<Record>,
    /// How many object files it installed.
    pub installed: usize,
}

fn clip_pad(text: &str, width: usize) -> String {
    let clipped: String = text.chars().take(width).collect();
    let pad = width - clipped.chars().count();
    format!("{clipped}{}", " ".repeat(pad))
}

/// Imports the downloads into the library; `echo` gets each line of progress.
pub fn run(options: &RunOptions, catalogue: &Catalogue, echo: &mut dyn Write) -> Result<RunResult> {
    let user_dir = match options.user_dir.as_deref().filter(|u| !u.is_empty()) {
        Some(u) => Path::new(u).to_path_buf(),
        None => default_user_dir(),
    };
    let library_text = pytext::abspath(&options.out);
    let library = Path::new(&library_text);
    fs::create_dir_all(library)?;
    let manifest = library.join("import.json");
    let mut previous = serde_json::Map::new();
    if manifest.exists() {
        let doc: Value = serde_json::from_str(&fs::read_to_string(&manifest)?)?;
        let listed = match doc.get("downloads") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a.clone(),
            Some(_) => return Err(Error::value("downloads is not a list")),
        };
        for r in listed {
            let folder = r.get("folder").and_then(Value::as_str).ok_or_else(|| Error::value("record without a folder"))?;
            previous.insert(folder.to_owned(), r.clone());
        }
    }
    let mut state = ImportState {
        openrct2: options.openrct2.clone(),
        force: options.force,
        known: known_hashes(&options.skip_known)?,
        ..ImportState::default()
    };
    state.owners = owners::load_owners(&user_dir)?;
    state.installed = owners::installed_objects(&user_dir, &state.owners)?;
    let before: BTreeSet<String> = state.owners.keys().cloned().collect();

    let mut records = Vec::new();
    for path in downloads(&options.paths, options.each)? {
        let record = import_one(&path, &mut state, &user_dir, library, &previous, catalogue)?;
        let shown = match (&record.skipped, &record.file) {
            (Some(s), _) if !s.is_empty() => s.clone(),
            (_, Some(_)) => "ok".to_owned(),
            _ => "not imported".to_owned(),
        };
        writeln!(echo, "{} {}", clip_pad(&record.folder, 60), shown)?;
        for w in &record.warnings {
            writeln!(echo, "  warning: {w}")?;
        }
        records.push(record);
    }
    let mut sources: Vec<String> = options.paths.iter().map(|d| pytext::abspath(d)).collect();
    sources.sort();
    owners::save_owners(&user_dir, &mut state.owners, &sources.join("|"), &state.claimed)?;
    name_parks(&mut records, catalogue)?;
    let playlist = pytext::path_text(&library.join(format!("{}.toml", file_slug(&options.name))));
    write_playlist(&playlist, &options.name, &records)?;
    fs::write(&manifest, json_indent1(&serde_json::json!({"version": 1, "downloads": records})))?;
    let done: Vec<&Record> = records.iter().filter(|r| r.file.is_some()).collect();
    let renamed = done.iter().filter(|r| r.name_source.as_deref() != Some("saved name")).count();
    writeln!(
        echo,
        "imported {} of {} downloads ({} converted, {} renamed); playlist: {}",
        done.len(),
        records.len(),
        done.iter().filter(|r| r.kind == Some(Kind::Legacy)).count(),
        renamed,
        playlist
    )?;
    let after: BTreeSet<String> = state.owners.keys().cloned().collect();
    let installed = after.difference(&before).count();
    Ok(RunResult { playlist, records, installed })
}

/// Installs the loose object files of one download as an import does; returns how many files were new and
/// the paths of its objects that were there already.
pub fn install_loose(path: &str, user_dir: Option<&Path>) -> Result<(usize, Vec<String>)> {
    let user_dir = user_dir.map_or_else(default_user_dir, Path::to_path_buf);
    let mut owners = owners::load_owners(&user_dir)?;
    let before: BTreeSet<String> = owners.keys().cloned().collect();
    let mut claimed = BTreeSet::new();
    let mut installed = owners::installed_objects(&user_dir, &owners)?;
    let archive = Archive::open(path)?;
    owners::install_objects(&archive, &user_dir, &mut installed, &mut owners, &mut claimed)?;
    owners::save_owners(&user_dir, &mut owners, &pytext::abspath(path), &claimed)?;
    let after: BTreeSet<String> = owners.keys().cloned().collect();
    let new: BTreeSet<String> = after.difference(&before).cloned().collect();
    let dest = owners::our_folder(&user_dir);
    let old = claimed.difference(&new).map(|f| pytext::path_text(&dest.join(f))).collect();
    Ok((new.len(), old))
}
