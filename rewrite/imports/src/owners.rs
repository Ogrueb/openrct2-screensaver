//! Loose object files shipped beside parks: what is installed, and which imports use each file.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use parkdata::parkinfo::{parkobj_json, Archive};
use parkdata::pytext;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::paths::{rstrip_latin1, sha256_hex, walk};

pub const OBJECT_EXTENSIONS: [&str; 2] = [".parkobj", ".dat"];
pub const OBJECT_SUBDIR: &str = "rct-screensaver";
pub const OWNERS_FILE: &str = "installed.json";
/// The source of files found in the folder without a record; no import replaces it.
pub const EARLIER: &str = "(installed before the record)";

/// One installed file: the object's identifier and the imports that use it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Owner {
    #[serde(default)]
    pub id: Option<String>,
    pub sources: Vec<String>,
}

pub type Owners = IndexMap<String, Owner>;
/// Object identifier to the file that provides it.
pub type Installed = IndexMap<String, String>;

pub fn is_object_file(name: &str) -> bool {
    let low = name.to_lowercase();
    OBJECT_EXTENSIONS.iter().any(|e| low.ends_with(e))
}

fn is_parkobj(name: &str) -> bool {
    name.to_lowercase().ends_with(".parkobj")
}

pub fn our_folder(user_dir: &Path) -> PathBuf {
    user_dir.join("object").join(OBJECT_SUBDIR)
}

/// The identifier of a loose object file: a `.parkobj`'s id, a `.DAT`'s 8-character name.
pub fn object_id(name: &str, blob: &[u8]) -> Option<String> {
    if is_parkobj(name) {
        return match parkobj_json(blob) {
            Ok(Value::Object(m)) => m.get("id").and_then(Value::as_str).map(str::to_owned), // a non-text id counts as none
            _ => None,
        };
    }
    if blob.len() >= 16 {
        let text: String = blob[4..12].iter().map(|&b| char::from(b)).collect();
        Some(rstrip_latin1(&text).to_owned())
    } else {
        None
    }
}

fn read_for_id(path: &Path, name: &str) -> Result<Vec<u8>> {
    if is_parkobj(name) {
        return Ok(fs::read(path)?);
    }
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(path)?.take(16).read_to_end(&mut head)?;
    Ok(head)
}

fn recorded(ours: &Path) -> Option<Result<Owners>> {
    let text = fs::read_to_string(ours.join(OWNERS_FILE)).ok()?;
    let doc: Value = serde_json::from_str(&text).ok()?;
    let files = doc.as_object()?.get("files")?;
    let owners: Owners = match serde_json::from_value(files.clone()) {
        Ok(o) => o,
        Err(e) => return Some(Err(Error::from(e))),
    };
    Some(Ok(owners.into_iter().filter(|(n, _)| ours.join(n).exists()).collect()))
}

/// Our object folder's record of which imports use each file. Files from before the record (or with a
/// broken one) are kept under [`EARLIER`], which no import replaces.
pub fn load_owners(user_dir: &Path) -> Result<Owners> {
    let ours = our_folder(user_dir);
    if let Some(found) = recorded(&ours) {
        return found;
    }
    let mut owners = Owners::new();
    if ours.is_dir() {
        let mut names: Vec<String> = fs::read_dir(&ours)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for n in names.into_iter().filter(|n| is_object_file(n)) {
            let blob = read_for_id(&ours.join(&n), &n)?;
            owners.insert(n.clone(), Owner { id: object_id(&n, &blob), sources: vec![EARLIER.to_owned()] });
        }
    }
    Ok(owners)
}

/// Records that the import `source` uses exactly the files in `claimed`, and deletes files no import uses.
pub fn save_owners(user_dir: &Path, owners: &mut Owners, source: &str, claimed: &BTreeSet<String>) -> Result<()> {
    let ours = our_folder(user_dir);
    let names: Vec<String> = owners.keys().cloned().collect();
    for name in names {
        let Some(owner) = owners.get_mut(&name) else { continue };
        let mut sources: Vec<String> = owner.sources.iter().filter(|s| *s != source).cloned().collect();
        if claimed.contains(&name) {
            sources.push(source.to_owned());
        }
        if sources.is_empty() {
            let _ = fs::remove_file(ours.join(&name));
            owners.shift_remove(&name);
        } else {
            owner.sources = sources;
        }
    }
    if !owners.is_empty() || ours.is_dir() {
        fs::create_dir_all(&ours)?;
        let doc = serde_json::json!({"version": 1, "files": owners});
        fs::write(ours.join(OWNERS_FILE), crate::pretty::json_indent1(&doc))?;
    }
    Ok(())
}

/// The objects already in the user object folder: those outside our folder, then our folder's recorded files.
pub fn installed_objects(user_dir: &Path, owners: &Owners) -> Result<Installed> {
    let root = user_dir.join("object");
    let mut found = Installed::new();
    for level in walk(&root, Some(OBJECT_SUBDIR)) {
        for n in level.files.iter().filter(|n| is_object_file(n)) {
            let path = level.top.join(n);
            let blob = read_for_id(&path, n)?;
            if let Some(ident) = object_id(n, &blob).filter(|i| !i.is_empty()) {
                found.entry(ident).or_insert_with(|| pytext::path_text(&path));
            }
        }
    }
    let ours = our_folder(user_dir);
    for (name, o) in owners {
        if let Some(id) = o.id.as_ref().filter(|i| !i.is_empty()) {
            found.entry(id.clone()).or_insert_with(|| pytext::path_text(&ours.join(name)));
        }
    }
    Ok(found)
}

/// One loose object of a download: its file name, identifier and where it is installed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectRecord {
    pub file: String,
    pub id: Option<String>,
    pub installed: Option<String>,
}

/// Copies the download's loose object files into the user object folder unless an object with the same
/// identifier is there already. Files of our folder it uses go into `claimed`, new ones into `owners`.
pub fn install_objects(
    archive: &Archive,
    user_dir: &Path,
    installed: &mut Installed,
    owners: &mut Owners,
    claimed: &mut BTreeSet<String>,
) -> Result<Vec<ObjectRecord>> {
    let dest = our_folder(user_dir);
    let dest_abs = pytext::abspath(&pytext::path_text(&dest));
    let mut out = Vec::new();
    for member in archive.files.iter().filter(|m| is_object_file(&m.name)) {
        let blob = archive.read(&member.name)?;
        let ident = object_id(&member.name, &blob);
        let present = ident.as_ref().is_some_and(|i| installed.contains_key(i));
        let base = pytext::basename(&member.name).to_owned();
        if !present {
            let mut target = dest.join(&base);
            if target.exists() {
                target = dest.join(format!("{}-{}", &sha256_hex(&blob)[..8], base));
            }
            fs::create_dir_all(&dest)?;
            fs::write(&target, &blob)?;
            let file = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            owners.insert(file, Owner { id: ident.clone(), sources: Vec::new() });
            if let Some(i) = ident.as_ref().filter(|i| !i.is_empty()) {
                installed.insert(i.clone(), pytext::path_text(&target));
            }
        }
        let where_ = ident.as_ref().and_then(|i| installed.get(i)).cloned();
        if let Some(w) = where_.as_ref().filter(|w| !w.is_empty()) {
            let parent = pytext::abspath(&pytext::path_text(Path::new(&pytext::abspath(w)).parent().unwrap_or(Path::new(""))));
            if parent == dest_abs {
                claimed.insert(pytext::basename(w).to_owned());
            }
        }
        out.push(ObjectRecord { file: base, id: ident, installed: where_ });
    }
    Ok(out)
}
