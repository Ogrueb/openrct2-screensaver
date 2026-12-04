//! The files of a park download: a zip, a folder it was unpacked to, or a single file.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::error::{Error, Result};
use crate::pytext;

pub const PARK_EXTENSIONS: [&str; 2] = [".park", ".sv6"];
pub const LEGACY_EXTENSIONS: [&str; 4] = [".sv6", ".sc6", ".sv4", ".sc4"];
const JUNK_NAMES: [&str; 3] = [".ds_store", "thumbs.db", "desktop.ini"];
const PARK_MAGIC: &[u8] = b"PARK";

/// Files archivers leave behind: macOS resource forks, Finder and Explorer metadata.
pub fn is_junk(member: &str) -> bool {
    let normal = member.replace('\\', "/");
    let parts: Vec<&str> = normal.split('/').collect();
    let last = parts.last().copied().unwrap_or("");
    parts.contains(&"__MACOSX") || last.starts_with("._") || JUNK_NAMES.contains(&last.to_lowercase().as_str())
}

/// A file of an archive: its name inside, size and modification time (seconds since the epoch).
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub name: String,
    pub size: u64,
    pub modified: f64,
}

#[derive(Debug)]
pub struct Archive {
    pub path: String,
    pub files: Vec<Member>,
}

fn is_zip(path: &str) -> bool {
    path.to_lowercase().ends_with(".zip")
}

fn mtime(meta: &fs::Metadata) -> Result<f64> {
    let t = meta.modified()?;
    Ok(match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(e) => -e.duration().as_secs_f64(),
    })
}

/// Seconds since the epoch of a zip entry's local date (the time zone is taken as UTC).
fn zip_time(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Result<f64> {
    if !(1..=12).contains(&month) {
        return Err(Error::value("month must be in 1..12"));
    }
    let days_in = |m: i64| match m {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=days_in(month)).contains(&day) {
        return Err(Error::value("day is out of range for month"));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(Error::value("time out of range"));
    }
    let days = crate::nedesigns::days_from_civil(year, month, day);
    Ok((days * 86_400 + hour * 3600 + minute * 60 + second) as f64)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<Member>) -> Result<()> {
    let mut dirs = Vec::new();
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            dirs.push(name);
        } else {
            names.push(name);
        }
    }
    dirs.sort();
    names.sort();
    for name in names {
        let full = dir.join(&name);
        let rel = full.strip_prefix(root).map(pytext::path_text).unwrap_or_default().replace('\\', "/");
        if !is_junk(&rel) {
            let meta = fs::metadata(&full)?;
            out.push(Member { name: rel, size: meta.len(), modified: mtime(&meta)? });
        }
    }
    for name in dirs {
        let full = dir.join(&name);
        let is_link = fs::symlink_metadata(&full).map(|m| m.file_type().is_symlink()).unwrap_or(false);
        if !is_link {
            walk(root, &full, out)?;
        }
    }
    Ok(())
}

impl Archive {
    pub fn open(path: &str) -> Result<Archive> {
        let mut files = Vec::new();
        let p = Path::new(path);
        if p.is_dir() {
            walk(p, p, &mut files)?;
        } else if is_zip(path) {
            let mut zip = zip::ZipArchive::new(crate::pytext::open_file(p)?)?;
            for i in 0..zip.len() {
                let entry = zip.by_index_raw(i)?;
                let name = entry.name().to_owned();
                if name.ends_with('/') || is_junk(&name) {
                    continue;
                }
                let t = entry.last_modified().ok_or_else(|| Error::value("no date"))?;
                let when = zip_time(
                    i64::from(t.year()),
                    i64::from(t.month()),
                    i64::from(t.day()),
                    i64::from(t.hour()),
                    i64::from(t.minute()),
                    i64::from(t.second()),
                )?;
                files.push(Member { name, size: entry.size(), modified: when });
            }
        } else {
            let meta = fs::metadata(p).map_err(|e| pytext::file_error(e, p))?;
            files.push(Member { name: pytext::basename(path).to_owned(), size: meta.len(), modified: mtime(&meta)? });
        }
        Ok(Archive { path: path.to_owned(), files })
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let p = Path::new(&self.path);
        if p.is_dir() {
            return Ok(fs::read(p.join(name))?);
        }
        if is_zip(&self.path) {
            let mut zip = zip::ZipArchive::new(crate::pytext::open_file(p)?)?;
            let mut out = Vec::new();
            zip.by_name(name)?.read_to_end(&mut out)?;
            return Ok(out);
        }
        Ok(crate::pytext::read_file(p)?)
    }

    fn head(&self, name: &str) -> Result<Vec<u8>> {
        let p = Path::new(&self.path);
        let mut out = Vec::new();
        if is_zip(&self.path) && !p.is_dir() {
            let mut zip = zip::ZipArchive::new(crate::pytext::open_file(p)?)?;
            zip.by_name(name)?.take(4).read_to_end(&mut out)?;
        } else {
            let file = if p.is_dir() { p.join(name) } else { p.to_path_buf() };
            fs::File::open(file)?.take(4).read_to_end(&mut out)?;
        }
        Ok(out)
    }

    fn ends_with_any(name: &str, extensions: &[&str]) -> bool {
        let low = name.to_lowercase();
        extensions.iter().any(|e| low.ends_with(e))
    }

    /// OpenRCT2 parks in the archive, by content.
    pub fn parks(&self) -> Result<Vec<&Member>> {
        let mut out = Vec::new();
        for f in &self.files {
            if Self::ends_with_any(&f.name, &PARK_EXTENSIONS) && self.head(&f.name)? == PARK_MAGIC {
                out.push(f);
            }
        }
        Ok(out)
    }

    /// RCT1/RCT2 saves and scenarios, which OpenRCT2 has to convert first.
    pub fn legacy(&self) -> Result<Vec<&Member>> {
        let mut out = Vec::new();
        for f in &self.files {
            if Self::ends_with_any(&f.name, &LEGACY_EXTENSIONS) && self.head(&f.name)? != PARK_MAGIC {
                out.push(f);
            }
        }
        Ok(out)
    }
}

/// The file that wins when an archive has several versions of a park: the most recently saved, then the
/// largest (the first of equals).
pub fn latest<'a>(files: &[&'a Member]) -> Result<&'a Member> {
    let mut best: Option<&Member> = None;
    for f in files {
        let better = match best {
            None => true,
            Some(b) => match f.modified.partial_cmp(&b.modified) {
                Some(std::cmp::Ordering::Greater) => true,
                Some(std::cmp::Ordering::Equal) => f.size > b.size,
                _ => false,
            },
        };
        if better {
            best = Some(f);
        }
    }
    best.ok_or_else(|| Error::value("max() arg is an empty sequence"))
}

/// The name and bytes of a `.park` file, or of one park inside a zip or folder (the member given, or the
/// latest).
pub fn read_park_bytes(path: &str, member: Option<&str>) -> Result<(String, Vec<u8>)> {
    let p = Path::new(path);
    if p.is_file() && !is_zip(path) {
        return Ok((path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_owned(), crate::pytext::read_file(p)?));
    }
    let archive = Archive::open(path)?;
    let parks = archive.parks()?;
    if parks.is_empty() {
        return Err(Error::value(format!("{path} contains no .park file")));
    }
    let member = match member {
        None => latest(&parks)?.name.clone(),
        Some(m) if parks.iter().any(|f| f.name == m) => m.to_owned(),
        Some(m) => {
            let names: Vec<String> = parks.iter().map(|f| format!("'{}'", f.name)).collect();
            return Err(Error::value(format!("{path} has no member {m:?}; available: [{}]", names.join(", "))));
        }
    };
    let bytes = archive.read(&member)?;
    Ok((member, bytes))
}
