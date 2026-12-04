//! Playlist entries for the parks of a download or a folder, and the command line.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value};

use super::archive::{is_junk, latest, Archive, LEGACY_EXTENSIONS};
use super::names::download_authors;
use crate::error::{Error, Result};
use crate::nedesigns::Catalogue;
use crate::pytext;

/// A playlist entry: `file` (absolute) and maybe `author`.
pub type Entry = Map<String, Value>;

const OBJECT_EXTENSIONS: [&str; 2] = [".parkobj", ".dat"];

fn ends_with_any(low: &str, extensions: &[&str]) -> bool {
    extensions.iter().any(|e| low.ends_with(e))
}

/// A playlist entry for one park file or download, and why it can't be used directly (or what else
/// needs installing): `(Some(entry), None)` or `(None, Some(reason))`, both when objects ship loose.
pub fn park_entry(catalogue: &Catalogue, path: &str) -> Result<(Option<Entry>, Option<String>)> {
    let name = pytext::basename(path);
    let low = name.to_lowercase();
    if ends_with_any(&low, &LEGACY_EXTENSIONS) {
        return Ok((None, Some(format!("{name} is an RCT save (needs converting)"))));
    }
    if ends_with_any(&low, &OBJECT_EXTENSIONS) {
        return Ok((None, Some(format!("{name} is a loose object (needs installing)"))));
    }
    let with_authors = |latest_park: Option<&str>| -> Result<Entry> {
        let mut entry = Map::new();
        entry.insert("file".into(), Value::String(pytext::abspath(path)));
        let authors = download_authors(catalogue, path, latest_park, None)?;
        if !authors.is_empty() {
            entry.insert("author".into(), Value::String(authors.join(", ")));
        }
        Ok(entry)
    };
    if low.ends_with(".zip") || Path::new(path).is_dir() {
        let read = Archive::open(path).and_then(|a| {
            let parks = a.parks()?.into_iter().cloned().collect::<Vec<_>>();
            let legacy = !a.legacy()?.is_empty();
            Ok((a, parks, legacy))
        });
        let (archive, parks, legacy) = match read {
            Ok(r) => r,
            Err(Error::Io(_) | Error::Value(_) | Error::Zip(_)) => {
                return Ok((None, Some(format!("{name} could not be read"))))
            }
            Err(e) => return Err(e),
        };
        if legacy && parks.is_empty() {
            return Ok((None, Some(format!("{name} holds an RCT save (needs converting)"))));
        }
        if parks.is_empty() {
            return Ok((None, Some(format!("{name} holds no park"))));
        }
        let loose = archive.files.iter().any(|f| ends_with_any(&f.name.to_lowercase(), &OBJECT_EXTENSIONS));
        let reason = loose.then(|| format!("{name} ships loose objects (need installing)"));
        let refs: Vec<_> = parks.iter().collect();
        let newest = latest(&refs)?.name.clone();
        return Ok((Some(with_authors(Some(&newest))?), reason));
    }
    if low.ends_with(".park") {
        return Ok((Some(with_authors(None)?), None));
    }
    Ok((None, Some(format!("{name} is not a park"))))
}

/// Park entries for every park in a folder, and the reasons `importparks.py` is needed instead.
pub fn scan_folder(catalogue: &Catalogue, folder: &str) -> Result<(Vec<Entry>, Vec<String>)> {
    let mut names: Vec<String> =
        std::fs::read_dir(folder)?.map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<_>>()?;
    names.sort();
    let (mut entries, mut reasons) = (Vec::new(), Vec::new());
    for name in names {
        let path = pytext::join(folder, &name);
        let low = name.to_lowercase();
        if is_junk(&name) {
            continue;
        }
        let wanted = LEGACY_EXTENSIONS.iter().chain(&OBJECT_EXTENSIONS).chain(&[".zip", ".park"]).any(|e| low.ends_with(e));
        if !(wanted || Path::new(&path).is_dir()) {
            continue;
        }
        let (entry, reason) = park_entry(catalogue, &path)?;
        if let Some(reason) = reason {
            if entry.is_some() || !(reason.ends_with("could not be read") || reason.ends_with("holds no park")) {
                reasons.push(reason);
            }
        }
        entries.extend(entry);
    }
    Ok((entries, reasons))
}

/// The tool's command line: prints a report for each park of each path.
pub fn main(paths: &[String], out: &mut dyn Write) -> Result<()> {
    for path in paths {
        if Path::new(path).is_file() && !path.to_lowercase().ends_with(".zip") {
            let data = crate::pytext::read_file(path)?;
            let name = path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_owned();
            print_report(&name, &data, out)?;
        } else {
            let archive = Archive::open(path)?;
            let members: Vec<String> = archive.parks()?.iter().map(|m| m.name.clone()).collect();
            for member in members {
                print_report(&member, &archive.read(&member)?, out)?;
            }
        }
    }
    Ok(())
}

fn print_report(name: &str, data: &[u8], out: &mut dyn Write) -> Result<()> {
    let file = parkread::park::ParkFile::parse(data)?;
    let report = serde_json::to_value(file.report(name)?)?;
    writeln!(out, "{}", crate::pyjson::dumps_indent(&report, 1))?;
    Ok(())
}
