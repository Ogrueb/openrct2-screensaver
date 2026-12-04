//! Playlist bundles: one zip that carries a playlist to another machine.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use parkdata::pyjson;
use parkdata::pytext;
use parkdata::pyval;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{Error, Result};
use crate::paths::{edits_path, relpath, sha256_file, slug, walk};

pub const FORMAT: i64 = 1;
const HEADER: &str = "Imported from a playlist bundle by tools/bundle.py; comments are not kept.";

/// A park as the bundle lists it; a park left out of the bundle has neither size nor digest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestPark {
    pub file: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: i64,
    pub name: String,
    pub created: String,
    pub includes_parks: bool,
    pub includes_build: bool,
    pub parks: Vec<ManifestPark>,
    pub profiles: Vec<String>,
}

/// What an import of a bundle did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Imported {
    pub playlist: String,
    pub missing: Vec<String>,
    pub built: bool,
    pub name: String,
}

pub fn sha256(path: &Path) -> Result<String> {
    Ok(sha256_file(path)?)
}

/// A member name that stays inside the folder it is unpacked to.
pub fn safe_member(name: &str) -> Result<&str> {
    let parts_bad = name.split(['\\', '/']).any(|p| p == "..");
    if name.starts_with(['/', '\\']) || parts_bad || name.contains(':') {
        return Err(Error::value(format!("bad path in bundle: {name}")));
    }
    Ok(name)
}

fn now_text() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    // civil date from days since 1970-01-01
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

fn parse_playlist(bytes: &[u8]) -> Result<Map<String, Value>> {
    let text = std::str::from_utf8(bytes).map_err(|e| Error::Toml(e.to_string()))?;
    match textkit::tomlwrite::parse(text, false)? {
        Value::Object(m) => Ok(m),
        _ => Err(Error::Toml("not a table".into())),
    }
}

fn parks_of(data: &Map<String, Value>) -> Result<Vec<Map<String, Value>>> {
    match data.get("park") {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|e| e.as_object().cloned().ok_or_else(|| Error::value("a park entry is not a table")))
            .collect(),
        Some(_) => Err(Error::value("park is not a list")),
    }
}

fn entry_file(e: &Map<String, Value>) -> Result<&str> {
    e.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("'file'"))
}

/// The playlist with its parks replaced by `entries`, as TOML.
fn playlist_with(data: &Map<String, Value>, entries: Vec<Map<String, Value>>) -> Result<String> {
    let mut doc = data.clone();
    doc.insert("park".to_owned(), Value::Array(entries.into_iter().map(Value::Object).collect()));
    Ok(textkit::tomlwrite::dumps(&Value::Object(doc), HEADER)?)
}

struct Shipped {
    path: PathBuf,
    file_name: String,
    ship: bool,
}

fn add_file(z: &mut ZipWriter<fs::File>, path: &Path, member: &str, method: CompressionMethod) -> Result<()> {
    let bytes = fs::read(path)?;
    z.start_file(member, SimpleFileOptions::default().compression_method(method).large_file(bytes.len() > 0xFFFF_FFFF))?;
    z.write_all(&bytes)?;
    Ok(())
}

fn zip_error(e: zip::result::ZipError) -> Error {
    Error::from(e)
}

/// Writes the bundle of a playlist; `build_dir` holds the playlist's built sequence and goes in only with
/// the parks. Returns the manifest.
pub fn export(
    playlist_path: &str,
    out_path: &str,
    parks: bool,
    build_dir: Option<&str>,
    profile_files: &[String],
    log: &mut dyn Write,
) -> Result<Manifest> {
    let data = parse_playlist(&fs::read(playlist_path)?)?;
    let base = pytext::path_text(Path::new(&pytext::abspath(playlist_path)).parent().unwrap_or(Path::new("")));
    let name = match data.get("name") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(v) if pyval::truthy(v) => return Err(Error::value("the playlist's name is not text")),
        _ => pytext::splitext(pytext::basename(playlist_path)).0.to_owned(),
    };
    let mut entries = Vec::new();
    let mut files: Vec<Shipped> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for e in parks_of(&data)? {
        let path = pytext::normpath(&pytext::join(&base, entry_file(&e)?));
        let use_it = e.get("use").is_none_or(pyval::truthy);
        let exists = Path::new(&path).exists();
        if !exists && use_it {
            return Err(Error::value(format!(
                "{path} is missing; a bundle needs every park it plays (untick it to leave it out)"
            )));
        }
        let mut file_name = pytext::basename(&path).to_owned();
        let (stem, ext) = {
            let (s, x) = pytext::splitext(&file_name);
            (s.to_owned(), x.to_owned())
        };
        let mut n = 2;
        while used.contains(&file_name.to_lowercase()) {
            file_name = format!("{stem}-{n}{ext}");
            n += 1;
        }
        used.push(file_name.to_lowercase());
        let mut entry = e.clone();
        entry.insert("file".to_owned(), Value::String(format!("parks/{file_name}")));
        entries.push(entry);
        files.push(Shipped { path: PathBuf::from(path), file_name, ship: use_it && exists });
    }
    let mut listed = Vec::new();
    for f in &files {
        listed.push(if f.ship {
            ManifestPark {
                file: f.file_name.clone(),
                size: Some(fs::metadata(&f.path)?.len()),
                sha256: Some(sha256_file(&f.path)?),
            }
        } else {
            ManifestPark { file: f.file_name.clone(), size: None, sha256: None }
        });
    }
    let mut manifest = Manifest {
        format: FORMAT,
        name: name.clone(),
        created: now_text(),
        includes_parks: parks,
        includes_build: false,
        parks: listed,
        profiles: Vec::new(),
    };
    let build_dir = build_dir.filter(|b| !b.is_empty());
    let mut built: Option<String> = None;
    if let (true, Some(dir)) = (parks, build_dir) {
        let folder = pytext::join(dir, &name);
        if !(Path::new(&folder).is_dir() && Path::new(&format!("{folder}.result.json")).exists()) {
            return Err(Error::value(format!("no build of {name} in {dir}; build it first")));
        }
        manifest.includes_build = true;
        built = Some(folder);
    }
    let tmp = format!("{out_path}.tmp");
    let mut z = ZipWriter::new(fs::File::create(&tmp)?);
    let written = write_members(&mut z, &data, entries, playlist_path, &files, parks, built.as_deref(), build_dir, profile_files, &mut manifest, log);
    // The file is closed with what was written, as the Python's `with` leaves it.
    let closed = z.finish().map(|_| ()).map_err(zip_error);
    written?;
    closed?;
    fs::rename(&tmp, out_path)?;
    let shipped = files.iter().filter(|f| f.ship).count();
    let ticked = if parks { format!(", files of the {shipped} ticked included") } else { String::new() };
    let build_note = if built.is_some() { ", build included" } else { "" };
    writeln!(log, "wrote {out_path} ({} parks{ticked}{build_note}, {} profiles)", files.len(), manifest.profiles.len())?;
    Ok(manifest)
}

#[allow(clippy::too_many_arguments)]
fn write_members(
    z: &mut ZipWriter<fs::File>,
    data: &Map<String, Value>,
    entries: Vec<Map<String, Value>>,
    playlist_path: &str,
    files: &[Shipped],
    parks: bool,
    built: Option<&str>,
    build_dir: Option<&str>,
    profile_files: &[String],
    manifest: &mut Manifest,
    log: &mut dyn Write,
) -> Result<()> {
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    z.start_file("playlist.toml", deflated)?;
    z.write_all(playlist_with(data, entries)?.as_bytes())?;
    let views = edits_path(playlist_path);
    if Path::new(&views).exists() {
        add_file(z, Path::new(&views), "playlist.views.json", CompressionMethod::Deflated)?;
    }
    for profile in profile_files {
        let base = pytext::basename(profile);
        add_file(z, Path::new(profile), &format!("profiles/{base}"), CompressionMethod::Deflated)?;
        manifest.profiles.push(base.to_owned());
    }
    if parks {
        for f in files.iter().filter(|f| f.ship) {
            writeln!(log, "park {}", f.file_name)?;
            add_file(z, &f.path, &format!("parks/{}", f.file_name), CompressionMethod::Stored)?; // parks are compressed already
        }
    }
    if let (Some(built), Some(build_dir)) = (built, build_dir) {
        let name = manifest.name.clone();
        for suffix in [".playlist.json", ".scores.json", ".result.json"] {
            let p = format!("{built}{suffix}");
            if Path::new(&p).exists() {
                add_file(z, Path::new(&p), &format!("build/{name}{suffix}"), CompressionMethod::Deflated)?;
            }
        }
        for folder in [built.to_owned(), format!("{built}.companions")] {
            for level in walk(Path::new(&folder), None) {
                for n in &level.files {
                    let full = level.top.join(n);
                    let rel = relpath(&pytext::path_text(&full), build_dir);
                    let method =
                        if n.ends_with(".park") { CompressionMethod::Stored } else { CompressionMethod::Deflated };
                    add_file(z, &full, &format!("build/{rel}"), method)?;
                }
            }
        }
    }
    z.start_file("bundle.json", deflated)?;
    let manifest_json = serde_json::to_value(&*manifest)?;
    z.write_all(pyjson::dumps_indent(&manifest_json, 1).as_bytes())?;
    Ok(())
}

/// A park file in `folder` (or below it) with the bundle's file name; the digest picks between several.
pub fn find_park(folder: Option<&str>, want: &ManifestPark) -> Result<Option<PathBuf>> {
    let Some(folder) = folder.filter(|f| !f.is_empty() && Path::new(f).is_dir()) else {
        return Ok(None);
    };
    let wanted = want.file.to_lowercase();
    let mut hits: Vec<PathBuf> = Vec::new();
    for level in walk(Path::new(folder), None) {
        hits.extend(level.files.iter().filter(|n| n.to_lowercase() == wanted).map(|n| level.top.join(n)));
    }
    if hits.len() > 1 {
        let mut same = Vec::new();
        for h in &hits {
            if Some(fs::metadata(h)?.len()) == want.size && Some(sha256_file(h)?) == want.sha256 {
                same.push(h.clone());
            }
        }
        if !same.is_empty() {
            hits = same;
        }
    }
    Ok(hits.into_iter().next())
}

/// Python's `repr` for the few JSON shapes a bundle's format member can have.
fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::String(s) => {
            let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
            let body: String = s
                .chars()
                .map(|c| match c {
                    '\\' => "\\\\".to_owned(),
                    '\n' => "\\n".to_owned(),
                    '\r' => "\\r".to_owned(),
                    '\t' => "\\t".to_owned(),
                    c if c == quote => format!("\\{c}"),
                    c if (c as u32) < 0x20 || c as u32 == 0x7f => format!("\\x{:02x}", c as u32),
                    c => c.to_string(),
                })
                .collect();
            format!("{quote}{body}{quote}")
        }
        Value::Array(a) => format!("[{}]", a.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            let items: Vec<String> = m.iter().map(|(k, v)| format!("{}: {}", py_repr(&Value::String(k.clone())), py_repr(v))).collect();
            format!("{{{}}}", items.join(", "))
        }
        Value::Number(_) => pyjson::dumps(v),
    }
}

fn member_bytes<R: Read + std::io::Seek>(z: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    z.by_name(name)?.read_to_end(&mut out)?;
    Ok(out)
}

fn extract<R: Read + std::io::Seek>(z: &mut ZipArchive<R>, name: &str, dest: &Path) -> Result<()> {
    let mut src = z.by_name(name)?;
    let mut out = fs::File::create(dest)?;
    std::io::copy(&mut src, &mut out)?;
    Ok(())
}

/// Where a bundle's contents go.
#[derive(Debug, Clone)]
pub struct Destinations<'a> {
    pub park_dir: Option<&'a str>,
    pub playlists: &'a str,
    pub profiles: &'a str,
    pub parks_to: &'a str,
    pub build_to: Option<&'a str>,
}

/// Unpacks a bundle. `backup` is called with each existing file before it is replaced.
pub fn import_bundle(
    bundle_path: &str,
    to: &Destinations<'_>,
    backup: &mut dyn FnMut(&Path),
    log: &mut dyn Write,
) -> Result<Imported> {
    let mut z = ZipArchive::new(fs::File::open(bundle_path)?)?;
    let names: Vec<String> = z.file_names().map(str::to_owned).collect();
    for n in &names {
        safe_member(n)?;
    }
    let manifest: Value = serde_json::from_slice(&member_bytes(&mut z, "bundle.json")?)?;
    let format = manifest.get("format").unwrap_or(&Value::Null);
    if format.as_i64() != Some(FORMAT) || !format.is_i64() {
        return Err(Error::value(format!(
            "unknown bundle format {} (this screensaver reads {FORMAT})",
            py_repr(format)
        )));
    }
    let data = parse_playlist(&member_bytes(&mut z, "playlist.toml")?)?;
    let name = manifest.get("name").and_then(Value::as_str).ok_or_else(|| Error::value("'name'"))?.to_owned();
    let slug = slug(&name);
    fs::create_dir_all(to.playlists)?;
    let target = pytext::join(to.playlists, &format!("{slug}.toml"));
    let listed: Vec<ManifestPark> = match manifest.get("parks") {
        Some(v) => serde_json::from_value(v.clone())?,
        None => return Err(Error::value("'parks'")),
    };
    let mut located: Vec<(String, String)> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    if manifest.get("includesParks").is_some_and(pyval::truthy) {
        let folder = pytext::join(to.parks_to, &slug);
        fs::create_dir_all(&folder)?;
        for want in &listed {
            let member = format!("parks/{}", want.file);
            if !names.contains(&member) {
                missing.push(want.file.clone());
                continue;
            }
            let dest = pytext::join(&folder, &want.file);
            let same = Path::new(&dest).exists()
                && Some(fs::metadata(&dest)?.len()) == want.size
                && Some(sha256_file(Path::new(&dest))?) == want.sha256;
            if !same {
                extract(&mut z, &member, Path::new(&dest))?;
            }
            located.push((want.file.clone(), dest));
        }
    } else {
        for want in &listed {
            match find_park(to.park_dir, want)? {
                Some(found) => located.push((want.file.clone(), pytext::path_text(&found))),
                None => missing.push(want.file.clone()),
            }
        }
    }
    let mut entries = Vec::new();
    for e in parks_of(&data)? {
        let file = entry_file(&e)?;
        let file_name = file.split_once('/').map_or(file, |(_, rest)| rest);
        let path = match located.iter().find(|(n, _)| n == file_name) {
            Some((_, p)) => p.clone(),
            None => pytext::join(to.park_dir.filter(|p| !p.is_empty()).unwrap_or(to.playlists), file_name),
        };
        let rel = relpath(&path, to.playlists);
        let mut entry = e.clone();
        entry.insert("file".to_owned(), Value::String(rel.replace('\\', "/")));
        entries.push(entry);
    }
    let text = playlist_with(&data, entries)?;
    backup(Path::new(&target));
    fs::write(&target, text)?;
    let views = edits_path(&target);
    if names.iter().any(|n| n == "playlist.views.json") {
        backup(Path::new(&views));
        fs::write(&views, member_bytes(&mut z, "playlist.views.json")?)?;
    }
    for profile in manifest.get("profiles").and_then(Value::as_array).cloned().unwrap_or_default() {
        let profile = profile.as_str().ok_or_else(|| Error::value("a profile name is not text"))?;
        fs::create_dir_all(to.profiles)?;
        let base = pytext::basename(profile);
        let dest = pytext::join(to.profiles, base);
        backup(Path::new(&dest));
        fs::write(&dest, member_bytes(&mut z, &format!("profiles/{base}"))?)?;
    }
    let mut built = false;
    if let (Some(build_to), true) = (to.build_to.filter(|b| !b.is_empty()), manifest.get("includesBuild").is_some_and(pyval::truthy)) {
        parkdata::userdata::clear_build(Path::new(build_to));
        for n in names.iter().filter(|n| n.starts_with("build/") && !n.ends_with('/')) {
            let mut dest = PathBuf::from(build_to);
            dest.extend(n["build/".len()..].split('/'));
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            extract(&mut z, n, &dest)?;
        }
        let result = Path::new(build_to).join(format!("{name}.result.json"));
        let mut info: Value = serde_json::from_str(&fs::read_to_string(&result)?)?;
        let obj = info.as_object_mut().ok_or_else(|| Error::value("the build result is not a table"))?;
        obj.insert("source".to_owned(), Value::String(pytext::abspath(&target)));
        fs::write(&result, pyjson::dumps_indent(&info, 1))?;
        built = true;
    }
    let missing_note = if missing.is_empty() { String::new() } else { format!(", {} missing ({})", missing.len(), missing.join(", ")) };
    let build_note = if built { ", build included" } else { "" };
    writeln!(log, "imported {target}: {} parks{missing_note}{build_note}", listed.len())?;
    Ok(Imported { playlist: target, missing, built, name })
}
