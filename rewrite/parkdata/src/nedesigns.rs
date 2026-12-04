//! Park names and builders from the New Element Designs catalogue, matched to a download by its name.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::Path;

use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Result};
use crate::pytext;

/// A builder and their share of the park.
#[derive(Debug, Clone, Deserialize)]
pub struct Builder(pub String, pub Value);

/// One park of the catalogue.
#[derive(Debug, Clone, Deserialize)]
pub struct Park {
    pub id: i64,
    pub name: String,
    pub stub: String,
    #[serde(default)]
    pub released: Option<String>,
    pub builders: Vec<Builder>,
}

/// What a download matched.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub released: Option<String>,
    pub builders: Vec<String>,
}

impl Entry {
    pub fn to_value(&self) -> Value {
        json!({"id": self.id, "name": self.name, "url": self.url, "released": self.released, "builders": self.builders})
    }
}

pub fn entry(p: &Park) -> Entry {
    Entry {
        id: p.id,
        name: p.name.clone(),
        url: format!("https://www.nedesigns.com/park/{}", p.stub),
        released: p.released.clone(),
        builders: p.builders.iter().map(|b| b.0.clone()).collect(),
    }
}

/// A name reduced to its ASCII letters and digits, lower case.
pub fn norm(s: &str) -> String {
    let s = s.replace('&', " and ").replace('@', " at ");
    s.nfkd().filter(char::is_ascii).map(|c| c.to_ascii_lowercase()).filter(char::is_ascii_alphanumeric).collect()
}

/// The normalised name from each start of a word (after each run of `-` or `_`), without the empty ones.
pub fn suffixes(name: &str) -> BTreeSet<String> {
    let mut starts = vec![0];
    let mut in_run = false;
    for (i, c) in name.char_indices() {
        let sep = c == '-' || c == '_';
        if in_run && !sep {
            starts.push(i);
        }
        in_run = sep;
    }
    if in_run {
        starts.push(name.len());
    }
    starts.into_iter().map(|i| norm(&name[i..])).filter(|s| !s.is_empty()).collect()
}

/// The parks of the catalogue and their indexes.
pub struct Catalogue {
    pub parks: Vec<Park>,
    by_id: HashMap<i64, usize>,
    by_name: HashMap<String, Vec<usize>>,
}

#[derive(Deserialize)]
struct File {
    parks: Vec<Park>,
}

/// Days from the civil date (proleptic Gregorian) to 1970-01-01.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn valid_date(y: i64, m: i64, d: i64) -> bool {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + i64::from(leap),
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// `datetime.date.fromisoformat("YYYY-MM-DD")` as a day number.
fn iso_days(text: &str) -> Result<i64> {
    let bad = || Error::value(format!("Invalid isoformat string: {text:?}"));
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !text.is_ascii() {
        return Err(bad());
    }
    let num = |s: &str| s.parse::<i64>().map_err(|_| bad());
    let (y, m, d) = (num(&text[..4])?, num(&text[5..7])?, num(&text[8..])?);
    if y < 1 || !valid_date(y, m, d) {
        return Err(bad());
    }
    Ok(days_from_civil(y, m, d))
}

impl Catalogue {
    pub fn new(parks: Vec<Park>) -> Self {
        let mut by_id = HashMap::new();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, p) in parks.iter().enumerate() {
            by_id.insert(p.id, i);
            let key = norm(&p.name);
            if !key.is_empty() {
                by_name.entry(key).or_default().push(i);
            }
        }
        Catalogue { parks, by_id, by_name }
    }

    /// The catalogue in a data file; an unreadable file gives an empty one.
    pub fn from_file(path: &Path) -> Catalogue {
        let parks = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<File>(&t).ok())
            .map(|f| f.parks)
            .unwrap_or_default();
        Catalogue::new(parks)
    }

    /// The catalogue shipped in `tools/data/nedesigns.json` under the project root.
    pub fn shipped() -> Catalogue {
        match crate::root::project_root() {
            Some(root) => Catalogue::from_file(&root.join("tools/data/nedesigns.json")),
            None => Catalogue::new(Vec::new()),
        }
    }

    /// The catalogue entry for a download (file or folder name), or `None`.
    pub fn match_download(&self, download: &str, saved_name: Option<&str>) -> Result<Option<Entry>> {
        let mut stem = pytext::basename(download.trim_end_matches(['/', '\\']));
        let (base, ext) = pytext::splitext(stem);
        if [".zip", ".park", ".sv6", ".sc6", ".7z", ".rar"].contains(&ext.to_lowercase().as_str()) {
            stem = base;
        }
        if let Some((head, tail)) = stem.rsplit_once('-') {
            let first6: String = stem.chars().take(6).collect();
            if (3..=5).contains(&tail.chars().count())
                && tail.chars().all(|c| c.is_ascii_digit())
                && !head.contains('\n')
                && !pytext::is_digit_str(&first6)
            {
                if let Some(&i) = tail.parse::<i64>().ok().and_then(|id| self.by_id.get(&id)) {
                    return Ok(Some(entry(&self.parks[i])));
                }
            }
        }
        let parts: Vec<&str> = stem.split('-').collect();
        let Some(date) = parse_yymmdd(parts[0]) else {
            return Ok(None);
        };
        if parts.len() < 3 {
            return Ok(None);
        }
        let name = parts[2..].join("-");
        let tokens: String = parts[2..].iter().map(|p| norm(p)).collect();
        let lookup = |name: &str| -> Vec<usize> {
            suffixes(name).iter().flat_map(|k| self.by_name.get(k).cloned().unwrap_or_default()).collect()
        };
        let mut cands = lookup(&name);
        if cands.is_empty() {
            cands = lookup(&trim_version(&name));
        }
        if cands.is_empty() {
            for (i, p) in self.parks.iter().enumerate() {
                let Some(released) = p.released.as_deref().filter(|r| !r.is_empty()) else {
                    continue;
                };
                if (iso_days(released)? - date).abs() <= 2 && names_in(p, &tokens) > 0 {
                    cands.push(i);
                }
            }
        }
        if cands.is_empty() {
            if let Some(saved) = saved_name.filter(|s| !s.is_empty()) {
                cands = self.by_name.get(&norm(saved)).cloned().unwrap_or_default();
            }
        }
        if cands.is_empty() {
            return Ok(None);
        }
        let mut unique: Vec<usize> = Vec::new();
        let mut seen: HashMap<i64, usize> = HashMap::new();
        for i in cands {
            match seen.get(&self.parks[i].id) {
                Some(&at) => unique[at] = i,
                None => {
                    seen.insert(self.parks[i].id, unique.len());
                    unique.push(i);
                }
            }
        }
        let mut scored = Vec::with_capacity(unique.len());
        for i in unique {
            let p = &self.parks[i];
            let gap = match p.released.as_deref().filter(|r| !r.is_empty()) {
                Some(r) => (iso_days(r)? - date).abs(),
                None => 9999,
            };
            scored.push(((names_in(p, &tokens), norm(&p.name).chars().count() as i64, -gap), i));
        }
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        if scored.len() > 1 && scored[1].0 == scored[0].0 {
            return Ok(None);
        }
        Ok(Some(entry(&self.parks[scored[0].1])))
    }
}

/// How many of a park's builders have a name (of three letters or more) inside the download's tokens.
fn names_in(p: &Park, tokens: &str) -> i64 {
    p.builders
        .iter()
        .filter(|b| {
            let n = norm(&b.0);
            n.len() >= 3 && tokens.contains(&n)
        })
        .count() as i64
}

/// The name without a trailing `-<digits>` or `_<digits>`.
fn trim_version(name: &str) -> String {
    let end = name.trim_end_matches(|c: char| c.is_numeric() && c.is_ascii_digit());
    if end.len() < name.len() && (end.ends_with('-') || end.ends_with('_')) {
        end[..end.len() - 1].to_owned()
    } else {
        name.to_owned()
    }
}

/// `datetime.strptime(text, "%y%m%d").date()` as a day number, or `None` when it does not parse.
fn parse_yymmdd(text: &str) -> Option<i64> {
    let re = Regex::new(r"^(\d\d)(1[0-2]|0[1-9]|[1-9])(3[01]|[12]\d|0[1-9]|[1-9]| [1-9])").ok()?;
    let caps = re.captures(text)?;
    if caps.get(0)?.end() != text.len() {
        return None;
    }
    let y: i64 = caps[1].parse().ok()?;
    let year = if y >= 69 { 1900 + y } else { 2000 + y };
    let m: i64 = caps[2].parse().ok()?;
    let d: i64 = caps[3].trim().parse().ok()?;
    valid_date(year, m, d).then(|| days_from_civil(year, m, d))
}

/// The tool's command line: prints each download's match.
pub fn main(args: &[String], catalogue: &Catalogue, out: &mut dyn Write) -> Result<()> {
    for d in args {
        let base: String = pytext::basename(d).chars().take(70).collect();
        let text = match catalogue.match_download(d, None)? {
            Some(m) => format!("{} by {}", m.name, m.builders.join(", ")),
            None => "no match".to_owned(),
        };
        let pad = 70usize.saturating_sub(base.chars().count());
        writeln!(out, "{base}{} {text}", " ".repeat(pad))?;
    }
    Ok(())
}
