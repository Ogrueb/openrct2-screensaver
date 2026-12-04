//! The park cache: each resolved park kept under a signature of everything it was resolved from, so a build
//! takes an unchanged park from it and editing one park rebuilds that park alone.
//!
//! The signature covers the playlist entry, the park's edit, its file, the profile it matched, the companion
//! library and show definitions (for parks with companion data) and the generator's own code. The park's saved
//! name and map size, which pick its profile, are remembered by file (`names.json`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use parkdata::{profiles, pyjson, pytext};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::defaults::Table;
use crate::edits::{park_key, Edits};
use crate::error::{Error, Result};
use crate::park::Park;
use crate::text::truthy;

/// Cached parks kept; the oldest go.
const KEEP: usize = 400;
const MAGIC: &[u8] = b"RCTPARK1\n";

/// A hash that changes whenever the generator does: of the running program's own file.
pub fn code_version() -> String {
    let mut hash = Sha1::new();
    match std::env::current_exe().and_then(fs::read) {
        Ok(bytes) => hash.update(&bytes),
        Err(_) => hash.update(env!("CARGO_PKG_VERSION").as_bytes()),
    }
    hex(&hash.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sorted_keys(value: &Value) -> Value {
    match value {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), sorted_keys(&m[k]))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_keys).collect()),
        other => other.clone(),
    }
}

/// The SHA-1 of a value written with sorted keys, as `json.dumps(value, sort_keys=True)`.
pub fn digest(value: &Value) -> String {
    hex(&Sha1::digest(pyjson::dumps(&sorted_keys(value)).as_bytes()))
}

fn sha1_of_file(path: &str) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hash = Sha1::new();
    let mut block = vec![0u8; 1 << 20];
    loop {
        let n = std::io::Read::read(&mut file, &mut block).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    Some(hex(&hash.finalize()))
}

/// The playlist-wide part of a park's signature.
pub struct SignatureContext<'a> {
    pub edits: &'a Edits,
    /// What only parks with companion data depend on (`companion_context`).
    pub companions: Option<&'a str>,
}

pub struct ParkCache {
    dir: PathBuf,
    /// What is known of each park file: its size and time, hash, saved name and map size.
    pub names: Map<String, Value>,
    code: String,
    last_code: Option<String>,
}

fn stat_of(path: &Path) -> Option<[i64; 2]> {
    let meta = fs::metadata(path).ok()?;
    let nanos = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some([i64::try_from(meta.len()).ok()?, i64::try_from(nanos).ok()?])
}

impl ParkCache {
    pub fn new(directory: &Path) -> Result<ParkCache> {
        fs::create_dir_all(directory)?;
        let names = match fs::read_to_string(directory.join("names.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        let last_code = fs::read_to_string(directory.join("code.txt")).ok().map(|t| pytext::strip(&t).to_owned()).filter(|c| !c.is_empty());
        Ok(ParkCache { dir: directory.to_path_buf(), names, code: code_version(), last_code })
    }

    /// The code version the cache was last written with; parks cached under it but not under this one changed
    /// only by a generator update.
    pub fn last_code(&self) -> Option<&str> {
        self.last_code.as_deref()
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// The file's id (its path and member) and its size and time.
    pub fn file_id(entry: &Table, base_dir: &str) -> Option<(String, [i64; 2])> {
        let file = entry.get("file")?.as_str()?;
        let path = pytext::abspath(&pytext::join(base_dir, file));
        let stat = stat_of(Path::new(&path))?;
        let member = entry.get("member").filter(|m| truthy(m)).and_then(Value::as_str).unwrap_or("");
        Some((format!("{path}|{member}"), stat))
    }

    /// The park's signature, or `None` when its file is unknown (never resolved, or changed). `code`: another
    /// generator version than this one.
    pub fn signature(
        &mut self,
        entry: &Table,
        base_dir: &str,
        context: &SignatureContext,
        park_profiles: &Table,
        code: Option<&str>,
    ) -> Result<Option<String>> {
        let id = Self::file_id(entry, base_dir);
        let wanted = id.as_ref().map(|(_, stat)| json!(stat));
        if let Some((ident, stat)) = &id {
            let moved = self.names.get(ident).is_some_and(|known| {
                known.get("stat") != wanted.as_ref()
                    && known.get("sha1").is_some_and(truthy)
                    && known.pointer("/stat/0").and_then(Value::as_i64) == Some(stat[0])
            });
            if moved {
                let same = sha1_of_file(ident.rsplit_once('|').map_or(ident, |p| p.0)).as_deref() == self.names[ident.as_str()]["sha1"].as_str();
                if same {
                    if let Some(known) = self.names.get_mut(ident).and_then(Value::as_object_mut) {
                        known.insert("stat".into(), json!(stat));
                    }
                    self.save_names();
                }
            }
        }
        let known = match &id {
            Some((ident, _)) => self.names.get(ident),
            None => None,
        };
        let Some(known) = known.filter(|k| k.get("stat") == wanted.as_ref() && wanted.is_some()) else {
            return Ok(None);
        };
        let file = entry.get("file").and_then(Value::as_str).ok_or_else(|| Error::value("a park entry needs a file"))?;
        let saved_name = known.get("savedName").and_then(Value::as_str).unwrap_or_default();
        let map_size = known.get("mapSize").and_then(Value::as_array).cloned().unwrap_or_default();
        let profile = profiles::find(park_profiles, &Value::Object(entry.clone()), saved_name, &map_size, pytext::basename(file))?;
        let ident = id.as_ref().map(|(i, _)| i.clone()).unwrap_or_default();
        let profile_part: Map<String, Value> = profile
            .and_then(Value::as_object)
            .map(|p| p.iter().filter(|(k, _)| k.as_str() != "path" && k.as_str() != "source").map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let mut parts = Map::new();
        parts.insert("code".into(), json!(code.unwrap_or(&self.code)));
        parts.insert("entry".into(), Value::Object(entry.clone()));
        // The playlist-wide options and layout are not part of the signature (the Python's line for them is
        // swallowed by a comment): a changed option alone keeps a cached park.
        let sha_or_stat = known.get("sha1").filter(|s| truthy(s)).cloned().unwrap_or_else(|| json!(wanted));
        parts.insert("file".into(), json!([ident, sha_or_stat]));
        parts.insert("edit".into(), context.edits.get(&park_key(entry)?).cloned().unwrap_or(Value::Null));
        parts.insert("profile".into(), Value::Object(profile_part));
        if known.get("hasStorage").is_some_and(truthy) || known.get("companions").is_some_and(truthy) {
            parts.insert("companions".into(), context.companions.map_or(Value::Null, |c| json!(c)));
        }
        Ok(Some(digest(&Value::Object(parts))))
    }

    fn entry_path(&self, signature: &str) -> PathBuf {
        self.dir.join(format!("{signature}.pkl"))
    }

    /// Whether a park is cached under this signature.
    pub fn has(&self, signature: &str) -> bool {
        self.entry_path(signature).exists()
    }

    /// The park cached under a signature, marked as recently used.
    pub fn get(&self, signature: &str) -> Option<Park> {
        let path = self.entry_path(signature);
        let bytes = fs::read(&path).ok()?;
        let rest = bytes.strip_prefix(MAGIC)?;
        let (length, rest) = rest.split_at_checked(8)?;
        let length = usize::try_from(u64::from_le_bytes(length.try_into().ok()?)).ok()?;
        let (json, data) = rest.split_at_checked(length)?;
        let mut park: Park = serde_json::from_slice(json).ok()?;
        park.data = data.to_vec();
        if let Ok(file) = fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(park)
    }

    fn save_names(&self) {
        let text = pyjson::dumps(&Value::Object(self.names.clone()));
        let temp = self.dir.join("names.json.tmp");
        if fs::write(&temp, text).is_ok() {
            let _ = fs::rename(&temp, self.dir.join("names.json"));
        }
    }

    /// Keeps a resolved park, and what is known of its file.
    pub fn put(&mut self, entry: &Table, base_dir: &str, context: &SignatureContext, park_profiles: &Table, park: &Park) -> Result<()> {
        let Some((ident, stat)) = Self::file_id(entry, base_dir) else {
            return Ok(());
        };
        let sha1 = sha1_of_file(ident.rsplit_once('|').map_or(&ident, |p| p.0));
        self.names.insert(
            ident,
            json!({"stat": stat, "sha1": sha1, "savedName": park.saved_name, "mapSize": [park.map_size.0, park.map_size.1],
                   "hasStorage": park.has_storage, "companions": !park.companions.is_empty()}),
        );
        self.save_names();
        let Some(signature) = self.signature(entry, base_dir, context, park_profiles, None)? else {
            return Ok(());
        };
        let json = serde_json::to_vec(park)?;
        let temp = self.dir.join(format!("{signature}.tmp"));
        let mut file = fs::File::create(&temp)?;
        file.write_all(MAGIC)?;
        file.write_all(&(json.len() as u64).to_le_bytes())?;
        file.write_all(&json)?;
        file.write_all(&park.data)?;
        drop(file);
        fs::rename(&temp, self.entry_path(&signature))?;
        if self.last_code.as_deref() != Some(self.code.as_str()) {
            fs::write(self.dir.join("code.txt"), &self.code)?;
            self.last_code = Some(self.code.clone());
        }
        self.prune();
        Ok(())
    }

    fn prune(&self) {
        let Ok(listing) = fs::read_dir(&self.dir) else { return };
        let mut files: Vec<(SystemTime, PathBuf)> = listing
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".pkl"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        if files.len() > KEEP {
            files.sort_by_key(|f| f.0);
            for (_, path) in files.iter().take(files.len() - KEEP) {
                let _ = fs::remove_file(path);
            }
        }
    }
}
