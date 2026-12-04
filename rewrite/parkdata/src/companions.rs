//! Companion plugins: the plugins some parks ship in their zip, run on the title screen.
//!
//! Each companion becomes its own intransient plugin file: the host (`plugin/dist/companion-host.js`)
//! followed by the companion's code wrapped in a function.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use regex::Regex;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};
use crate::profiles::{Definitions, Table};
use crate::pyval::{as_key_int, float_value, get, items, py_eq, remove, to_float, to_int, truthy, NULL};
use crate::{pyjson, pytext};

const UTILITY_PLUGINS: [&str; 1] = ["Peep Editor"];
pub const FILE_PREFIX: &str = "rct-screensaver-companion-";
const ADVANCEDTRACK_LOCK: i64 = 50;
const STORAGE_KEYS: [(&str, &str); 2] = [("AdvancedTrack", "Oli414.AdvancedTrack"), ("AnimationService Spacek", "AnimationService")];

/// Every track element of a park: `(x, y, ride)`.
pub type Track = HashSet<(i64, i64, i64)>;

/// A companion's label (its file name) and its code.
#[derive(Debug, Clone, PartialEq)]
pub struct Companion {
    pub label: String,
    pub code: String,
}

/// What a companion's `registerPlugin` call says about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub name: String,
    pub version: String,
    pub kind: Option<String>,
    pub target_api_version: Option<i64>,
}

impl Meta {
    pub fn to_value(&self) -> Value {
        json!({"name": self.name, "version": self.version, "type": self.kind, "targetApiVersion": self.target_api_version})
    }
}

/// The newest version of a companion found in the playlist.
#[derive(Debug, Clone)]
pub struct LibraryEntry {
    pub companion: Companion,
    pub meta: Meta,
}

/// Companions by registered name.
pub type Library = BTreeMap<String, LibraryEntry>;

/// One element of a version key: numbers sort before text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VersionPart(pub i64, pub i64, pub String);

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|_| unreachable!("fixed pattern {pattern}"))
}

/// macOS resource forks that archivers leave in zips.
pub fn is_junk(member: &str) -> bool {
    member.contains("__MACOSX/") || member.rsplit('/').next().unwrap_or("").starts_with("._")
}

fn decode_utf8_sig(bytes: Vec<u8>) -> Result<String> {
    let text = String::from_utf8(bytes).map_err(|e| Error::value(e.to_string()))?;
    Ok(text.strip_prefix('\u{feff}').map_or(text.clone(), str::to_owned))
}

fn open_zip(path: &str) -> Result<zip::ZipArchive<fs::File>> {
    Ok(zip::ZipArchive::new(fs::File::open(path)?)?)
}

fn read_member(zip: &mut zip::ZipArchive<fs::File>, name: &str) -> Result<String> {
    let mut bytes = Vec::new();
    zip.by_name(name)?.read_to_end(&mut bytes)?;
    decode_utf8_sig(bytes)
}

/// The companions of a park entry.
pub fn find(entry: &Value, base_dir: &str) -> Result<Vec<Companion>> {
    let file = get(entry, "file")?.as_str().ok_or_else(|| Error::value("file must be a string"))?;
    let path = pytext::join(base_dir, file);
    let wanted = entry.get("companions").unwrap_or(&Value::Null);
    let wanted = if entry.get("companions").is_none() { &Value::String("auto".into()) } else { wanted };
    let is_zip = path.to_lowercase().ends_with(".zip");
    if wanted.as_str() == Some("auto") {
        if !is_zip {
            return Ok(Vec::new());
        }
        let mut zip = open_zip(&path)?;
        let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
        names.sort();
        let mut out = Vec::new();
        for m in names.iter().filter(|m| m.to_lowercase().ends_with(".js") && !is_junk(m)) {
            let code = read_member(&mut zip, m)?;
            let label = m.rsplit('/').next().unwrap_or("").to_owned();
            if !is_utility(&code, &label) {
                out.push(Companion { label, code });
            }
        }
        return Ok(out);
    }
    let Value::Array(list) = wanted else {
        return Err(Error::value(format!("{file}: companions must be \"auto\" or a list of files")));
    };
    let mut found = Vec::new();
    for name in list {
        let name = name.as_str().ok_or_else(|| Error::value("a companion is named by a string"))?;
        let local = pytext::join(base_dir, name);
        if Path::new(&local).is_file() {
            let code = decode_utf8_sig(fs::read(&local)?)?;
            found.push(Companion { label: pytext::basename(name).to_owned(), code });
        } else if is_zip {
            let mut zip = open_zip(&path)?;
            let member = zip
                .file_names()
                .find(|m| *m == name || m.rsplit('/').next() == Some(name))
                .map(str::to_owned)
                .ok_or_else(|| Error::value(format!("{file}: companion '{name}' is neither a file nor in the zip")))?;
            let code = read_member(&mut zip, &member)?;
            found.push(Companion { label: member.rsplit('/').next().unwrap_or("").to_owned(), code });
        } else {
            return Err(Error::value(format!("{file}: companion file '{name}' not found")));
        }
    }
    Ok(found)
}

/// Whether a bundled script is one of the utility plugins (by its `registerPlugin` name).
pub fn is_utility(code: &str, label: &str) -> bool {
    metadata(code, label).is_ok_and(|m| UTILITY_PLUGINS.contains(&m.name.as_str()))
}

fn head_of(code: &str, at: usize) -> &str {
    let rest = &code[at..];
    match rest.char_indices().nth(2000) {
        Some((end, _)) => &rest[..end],
        None => rest,
    }
}

fn field(head: &str, key: &str, pattern: &str) -> Option<String> {
    let re = regex(&format!(r"\b{key}\s*:\s*{pattern}"));
    re.captures(head).map(|c| c[1].to_owned())
}

/// Name, version and target API version from the companion's `registerPlugin` call (or the object it
/// passes, when that is a variable).
pub fn metadata(code: &str, label: &str) -> Result<Meta> {
    let at = code.find("registerPlugin(").ok_or_else(|| Error::value(format!("companion {label} has no registerPlugin call")))?;
    let mut head = head_of(code, at);
    let passed = regex(r"^registerPlugin\(\s*([A-Za-z_$][\w$]*)\s*\)");
    if let Some(c) = passed.captures(head) {
        let defined = regex(&format!(r"\b{}\s*=\s*\{{", regex::escape(&c[1])));
        if let Some(m) = defined.find(code) {
            head = head_of(code, m.start());
        }
    }
    let string = r#"["']([^"']*)["']"#;
    let name = field(head, "name", string).filter(|n| !n.is_empty());
    let Some(name) = name else {
        return Err(Error::value(format!("companion {label}: can't read its name from registerPlugin")));
    };
    let version = match field(head, "version", string) {
        Some(v) => v,
        None => field(head, "version", r"([A-Za-z_$][\w$]*)")
            .and_then(|ident| {
                let re = regex(&format!(r"\b{}\s*=\s*{string}", regex::escape(&ident)));
                re.captures(code).map(|c| c[1].to_owned())
            })
            .unwrap_or_default(),
    };
    let target = match field(head, "targetApiVersion", r"(\d+)") {
        Some(t) => Some(t.parse::<i64>().map_err(|e| Error::value(e.to_string()))?),
        None => None,
    };
    Ok(Meta { name, version, kind: field(head, "type", string), target_api_version: target })
}

/// Sort key for version strings: numeric parts compare as numbers.
pub fn version_key(version: &str) -> Result<Vec<VersionPart>> {
    version
        .split(['.', '-', '+', ' '])
        .map(|p| {
            if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) {
                p.parse::<i64>().map(|n| VersionPart(0, n, String::new())).map_err(|e| Error::value(e.to_string()))
            } else {
                Ok(VersionPart(1, 0, p.to_owned()))
            }
        })
        .collect()
}

/// Park storage keys a companion's data lives under.
pub fn storage_keys(code: &str, name: &str) -> BTreeSet<String> {
    let mut keys: BTreeSet<String> = STORAGE_KEYS.iter().filter(|(n, _)| *n == name).map(|(_, k)| (*k).to_owned()).collect();
    let named = regex(r#"getParkStorage\(\s*["']([^"']+)["']\s*\)"#);
    keys.extend(named.captures_iter(code).map(|c| c[1].to_owned()));
    if regex(r"getParkStorage\(\s*\)").is_match(code) {
        keys.insert(name.to_owned());
    }
    keys
}

/// Whether a storage value holds anything beyond empty objects and lists.
pub fn has_data(value: &Value) -> bool {
    match value {
        Value::Object(m) => m.values().any(has_data),
        Value::Array(a) => a.iter().any(has_data),
        other => !other.is_null(),
    }
}

fn in_track(track: Option<&Track>, x: &Value, y: &Value, ride: &Value) -> Result<bool> {
    let track = track.ok_or_else(|| Error::value("argument of type 'NoneType' is not iterable"))?;
    Ok(match (as_key_int(x), as_key_int(y), as_key_int(ride)) {
        (Some(x), Some(y), Some(r)) => track.contains(&(x, y, r)),
        _ => false,
    })
}

/// An AdvancedTrack feature is live only if its ride has track on one of its tiles.
pub fn advancedtrack_live(ride: &Value, feature: &Value, track: Option<&Track>) -> Result<bool> {
    let mut tiles: Vec<(&Value, &Value)> = vec![(get(feature, "startX")?, get(feature, "startY")?)];
    for t in items(get(feature, "affectedTiles")?)? {
        tiles.push((get(t, "x")?, get(t, "y")?));
    }
    for key in ["trigger", "action"] {
        let inner = get(feature, key)?;
        if truthy(inner) {
            tiles.push((get(inner, "x")?, get(inner, "y")?));
        } else {
            tiles.push((&NULL, &NULL));
        }
    }
    for (x, y) in tiles {
        if in_track(track, x, y, ride)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn rides_of(data: &Value) -> Result<Vec<&Value>> {
    let park = get(data, "ParkData")?;
    let park = if truthy(park) { park } else { &NULL };
    let rides = if park.is_null() { &NULL } else { get(park, "rides")? };
    Ok(items(rides)?.iter().collect())
}

pub fn advancedtrack_has_live(data: &Value, track: Option<&Track>) -> Result<bool> {
    for ride in rides_of(data)? {
        for f in items(get(ride, "features")?)? {
            if advancedtrack_live(get(ride, "rideId")?, f, track)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Checks that a companion's data matches the park.
type LiveCheck = fn(&Value, Option<&Track>) -> Result<bool>;

fn live_check(name: &str) -> Option<LiveCheck> {
    (name == "AdvancedTrack").then_some(advancedtrack_has_live as LiveCheck)
}

/// The newest version of each companion shipped by any park in the playlist.
pub fn library(entries: &[Value], base_dir: &str) -> Result<Library> {
    let mut best = Library::new();
    for entry in entries {
        let auto = match get(entry, "companions")? {
            Value::Null if entry.get("companions").is_none() => true,
            v => v.as_str() == Some("auto"),
        };
        if !auto {
            continue;
        }
        for companion in find(entry, base_dir)? {
            let meta = metadata(&companion.code, &companion.label)?;
            let newer = match best.get(&meta.name) {
                None => true,
                Some(known) => version_key(&meta.version)? > version_key(&known.meta.version)?,
            };
            if newer {
                best.insert(meta.name.clone(), LibraryEntry { companion, meta });
            }
        }
    }
    Ok(best)
}

/// A park's companions with the library applied: each at the newest version in the playlist, plus any
/// library companion whose data the park holds.
pub fn complete(
    found: &[Companion],
    lib: &Library,
    storage: &Value,
    track: Option<&Track>,
    entry: &Value,
) -> Result<Vec<Companion>> {
    let mut out = Vec::new();
    let mut names = HashSet::new();
    for c in found {
        let name = metadata(&c.code, &c.label)?.name;
        out.push(lib.get(&name).map_or_else(|| c.clone(), |newest| newest.companion.clone()));
        names.insert(name);
    }
    let auto = entry.get("companions").is_none_or(|c| c.as_str() == Some("auto"));
    if auto {
        for (name, known) in lib {
            if names.contains(name) {
                continue;
            }
            let live = live_check(name);
            let mut holds = false;
            for key in storage_keys(&known.companion.code, name) {
                let Some(data) = storage.get(&key) else { continue };
                if has_data(data) && live.map_or(Ok(true), |check| check(data, track))? {
                    holds = true;
                    break;
                }
            }
            if holds {
                out.push(known.companion.clone());
            }
        }
    }
    Ok(out)
}

/// The custom game action a companion's plugin registers to start its shows.
pub fn show_action(name: &str) -> String {
    format!("rctscreensaver-show-{}", slug(name))
}

fn int_tile(v: &Value, key: &str) -> Result<i64> {
    to_int(get(v, key)?)
}

fn pyint(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

fn tiles_json(tiles: &BTreeSet<(i64, i64)>) -> Value {
    Value::Array(tiles.iter().map(|(x, y)| json!([x, y])).collect())
}

fn walk_animations<'a>(value: &'a Value, lists: &mut Vec<&'a Vec<Value>>) {
    match value {
        Value::Array(a) if !a.is_empty() && a.iter().all(|x| x.as_object().is_some_and(|m| m.contains_key("frames"))) => {
            lists.push(a);
        }
        Value::Object(m) => m.values().for_each(|v| walk_animations(v, lists)),
        _ => {}
    }
}

/// Spots from Animator's own data in park storage: the tiles its triggers watch and the tile boxes its
/// actions change.
pub fn animator_spots(storage: &Value) -> Result<Vec<Table>> {
    let mut lists = Vec::new();
    walk_animations(storage, &mut lists);
    let mut spots = Vec::new();
    for animations in lists {
        for a in animations {
            let mut tiles = BTreeSet::new();
            let trigger = get(a, "trigger")?;
            let trigger = if truthy(trigger) { trigger } else { &Value::Object(Map::new()) };
            let tile = get(trigger, "tile")?;
            let tile_table = tile.as_object().filter(|m| m.contains_key("x"));
            if tile_table.is_some() {
                tiles.insert((int_tile(tile, "x")?, int_tile(tile, "y")?));
            }
            for frame in items(get(a, "frames")?)? {
                for action in items(get(frame, "actions")?)? {
                    let boxed = get(action, "tiles")?;
                    if let Some(b) = boxed.as_object().filter(|b| b.contains_key("from") && b.contains_key("to")) {
                        let (from, to) = (&b["from"], &b["to"]);
                        let (xa, xb) = (int_tile(from, "x")?, int_tile(to, "x")?);
                        let (ya, yb) = (int_tile(from, "y")?, int_tile(to, "y")?);
                        for x in xa.min(xb)..=xa.max(xb) {
                            for y in ya.min(yb)..=ya.max(yb) {
                                tiles.insert((x, y));
                            }
                        }
                    }
                }
            }
            if tiles.is_empty() {
                continue;
            }
            let name = [get(a, "name")?, get(a, "id")?].into_iter().find(|v| truthy(v)).cloned().unwrap_or_else(|| json!("animation"));
            let mut spot = Table::new();
            spot.insert("name".into(), name);
            spot.insert("tiles".into(), tiles_json(&tiles));
            let has_ride = trigger.as_object().is_some_and(|t| t.contains_key("rideId"));
            if has_ride {
                spot.insert("ride".into(), Value::from(int_tile(trigger, "rideId")?));
            }
            let interval_raw = get(a, "intervalTicks")?;
            let interval = if truthy(interval_raw) { to_int(interval_raw)? } else { 1 };
            let length = get(a, "length")?;
            if get(trigger, "type")?.as_str() == Some("rideEnters") && has_ride && tile.is_object() {
                if let Some(length) = pyint(length).filter(|l| *l >= 0) {
                    let (x, y) = (int_tile(tile, "x")?, int_tile(tile, "y")?);
                    let ride = spot["ride"].clone();
                    spot.insert(
                        "cue".into(),
                        json!({"ride": ride, "tiles": [x, y, x, y], "ticks": (length + 1) * interval, "follow": ride}),
                    );
                }
            }
            spots.push(spot);
        }
    }
    Ok(spots)
}

fn number_or(v: &Value, default: i64) -> Result<i64> {
    match v {
        Value::Null if default == i64::MIN => Err(Error::value("unsupported operand")),
        Value::Null => Ok(default),
        _ => pyint(v).ok_or_else(|| Error::value("integer expected")),
    }
}

/// AdvancedTrack's lifts: track pieces that carry a train up or down, at the middle of their travel.
pub fn advancedtrack_spots(data: &Value, track: Option<&Track>) -> Result<Vec<Table>> {
    let mut spots = Vec::new();
    for ride in rides_of(data)? {
        for f in items(get(ride, "features")?)? {
            let mut tiles = BTreeSet::new();
            for t in items(get(f, "affectedTiles")?)? {
                let x = match t.get("x") {
                    None => -1,
                    Some(v) => pyint(v).ok_or_else(|| Error::value("'>=' not supported"))?,
                };
                if x >= 0 {
                    tiles.insert((x, int_tile(t, "y")?));
                }
            }
            let kind_is_lift = py_eq(get(f, "type")?, &json!(1));
            if !(kind_is_lift && !tiles.is_empty()) {
                continue;
            }
            let ride_id = get(ride, "rideId")?;
            if !advancedtrack_live(ride_id, f, track)? {
                continue;
            }
            let start_z = number_or(f.get("startZ").unwrap_or(&Value::Null), 0)?;
            let end_z = number_or(f.get("endZ").unwrap_or(&Value::Null), 0)?;
            let speed = get(f, "speed")?;
            let speed = if truthy(speed) { pyint(speed).ok_or_else(|| Error::value("integer expected"))? } else { 100 };
            let travel = pytext::floor_div((end_z - start_z).abs() * 100, speed.max(1));
            let ride_no = pyint(ride_id).ok_or_else(|| Error::value("%d format: a real number is required"))?;
            let mut spot = Table::new();
            spot.insert("name".into(), Value::from(format!("lift (ride {ride_no})")));
            spot.insert("tiles".into(), tiles_json(&tiles));
            spot.insert("z".into(), Value::from(pytext::floor_div(start_z + end_z, 2)));
            spot.insert("ride".into(), ride_id.clone());
            let (x, y) = (get(f, "startX")?, get(f, "startY")?);
            if let (Some(x), Some(y)) = (pyint(x), pyint(y)) {
                spot.insert("cue".into(), json!({"ride": ride_id, "tiles": [x, y, x, y], "ticks": ADVANCEDTRACK_LOCK + travel}));
            }
            spot.insert("off".into(), Value::Bool(true));
            spots.push(spot);
        }
    }
    Ok(spots)
}

/// Game ticks an AnimationService animation runs; `None` when it loops forever.
pub fn animationservice_ticks(animation: &Value) -> Result<Option<i64>> {
    let loops = match animation.get("numLoops") {
        None => 0,
        Some(v) => match pyint(v) {
            Some(n) if n >= 0 => n,
            _ => return Ok(None),
        },
    };
    let mut last = 0;
    for f in items(get(animation, "animationFrames")?)? {
        let mut best = 0;
        for key in ["index", "maxIndex"] {
            let v = get(f, key)?;
            let n = if truthy(v) { pyint(v).ok_or_else(|| Error::value("integer expected"))? } else { 0 };
            best = best.max(n);
        }
        last = last.max(best);
    }
    let interval = get(animation, "tickInterval")?;
    let interval = if truthy(interval) { to_int(interval)? } else { 1 };
    Ok(Some((last + 1) * interval * (loops + 1)))
}

fn tiles_of(spot: &Table) -> Result<Vec<(i64, i64)>> {
    let list = spot.get("tiles").ok_or_else(|| Error::value("a spot needs tiles"))?;
    items(list)?
        .iter()
        .map(|t| match t.as_array().map(Vec::as_slice) {
            Some([x, y]) => Ok((as_key_int(x).ok_or_else(|| Error::value("tile"))?, as_key_int(y).ok_or_else(|| Error::value("tile"))?)),
            _ => Err(Error::value("a tile is a pair")),
        })
        .collect()
}

fn coordinate(v: &Value, key: &str) -> Result<i64> {
    as_key_int(get(v, key)?).ok_or_else(|| Error::value("integer coordinate expected"))
}

/// AnimationService's triggers: the boxes its position sensors watch (world coordinates).
pub fn animationservice_spots(data: &Value) -> Result<Vec<Table>> {
    let mut spots = Vec::new();
    let mut animations: HashMap<String, &Value> = HashMap::new();
    for a in items(get(data, "animations")?)? {
        if a.is_object() {
            animations.insert(get(a, "name")?.to_string(), a);
        }
    }
    for trigger in items(get(data, "triggers")?)? {
        let mut durations = Vec::new();
        for n in items(get(trigger, "targetAnimations")?)? {
            if let Some(a) = animations.get(&n.to_string()) {
                durations.push(animationservice_ticks(a)?);
            }
        }
        for sensor in items(get(trigger, "sensors")?)? {
            let (lo, hi) = (get(sensor, "minPosition")?, get(sensor, "maxPosition")?);
            let has_x = |v: &Value| v.as_object().is_some_and(|m| m.contains_key("x"));
            if !(has_x(lo) && has_x(hi)) {
                continue;
            }
            let (x0, x1) = (pytext::floor_div(coordinate(lo, "x")?, 32), pytext::floor_div(coordinate(hi, "x")?, 32));
            let (y0, y1) = (pytext::floor_div(coordinate(lo, "y")?, 32), pytext::floor_div(coordinate(hi, "y")?, 32));
            let mut tiles = Vec::new();
            for x in x0..=x1 {
                for y in y0..=y1 {
                    tiles.push((x, y));
                }
            }
            let name = get(trigger, "name")?;
            let mut spot = Table::new();
            spot.insert("name".into(), if truthy(name) { name.clone() } else { json!("trigger") });
            spot.insert("tiles".into(), Value::Array(tiles.iter().map(|(x, y)| json!([x, y])).collect()));
            if lo.get("z").is_some() && hi.get("z").is_some() {
                spot.insert("z".into(), Value::from(pytext::floor_div(coordinate(lo, "z")? + coordinate(hi, "z")?, 2)));
            }
            if let Some(ride) = get(sensor, "rideId")?.as_i64().filter(|r| *r != 65535) {
                spot.insert("ride".into(), Value::from(ride));
            }
            let ticks: Vec<i64> = durations.iter().flatten().copied().collect();
            if !ticks.is_empty() && ticks.len() == durations.len() {
                let (first, last) = (
                    tiles.first().ok_or_else(|| Error::value("list index out of range"))?,
                    tiles.last().ok_or_else(|| Error::value("list index out of range"))?,
                );
                let mut cue = Table::new();
                cue.insert("tiles".into(), json!([first.0, first.1, last.0, last.1]));
                cue.insert("ticks".into(), Value::from(ticks.iter().copied().max().unwrap_or(0)));
                let cars: Vec<Value> = items(get(sensor, "entities")?)?.iter().filter(|c| c.is_i64()).cloned().collect();
                if !cars.is_empty() {
                    cue.insert("cars".into(), Value::Array(cars));
                } else if let Some(ride) = spot.get("ride") {
                    cue.insert("ride".into(), ride.clone());
                }
                if cue.contains_key("cars") || cue.contains_key("ride") {
                    spot.insert("cue".into(), Value::Object(cue));
                }
            }
            spots.push(spot);
        }
    }
    Ok(spots)
}

/// A RCTAnimator frame's Delay in game ticks (saved as a string).
pub fn levis_delay(frame: &Value) -> Result<i64> {
    let delay = get(frame, "Delay")?;
    if !truthy(delay) {
        return Ok(0);
    }
    Ok(to_int(delay).unwrap_or(0).max(0))
}

/// `list[:end]` with Python's negative-index rule: how many items it keeps.
fn slice_end(len: usize, end: i64) -> usize {
    if end >= 0 {
        (end as usize).min(len)
    } else {
        len.saturating_sub(end.unsigned_abs() as usize)
    }
}

/// RCTAnimator: the tiles its frames change, and where a car triggers it.
pub fn levis_spots(data: &Value) -> Result<Vec<Table>> {
    let mut spots = Vec::new();
    let animations = get(data, "animations")?;
    let animations = if truthy(animations) { get(animations, "Animations")? } else { &NULL };
    for a in items(animations)? {
        if get(a, "Active")? == &Value::Bool(false) {
            continue;
        }
        let mut tiles = BTreeSet::new();
        let mut heights: Vec<i64> = Vec::new();
        let frames = items(get(a, "Frames")?)?;
        for frame in frames {
            for e in items(get(frame, "Elements")?)? {
                tiles.insert((to_int(get(e, "TileX")?)?, to_int(get(e, "TileY")?)?));
                if let Some(h) = pyint(get(e, "ElementHeight")?) {
                    heights.push(h * 8);
                }
            }
        }
        let name = get(a, "Name")?;
        let mut spot = Table::new();
        spot.insert("name".into(), if truthy(name) { name.clone() } else { json!("animation") });
        for t in items(get(a, "Triggers")?)? {
            if get(t, "Type")?.as_str() != Some("carOnTrack") {
                continue;
            }
            let x = pytext::floor_div(to_int(get(t, "CarOnTrackX")?)?, 32);
            let y = pytext::floor_div(to_int(get(t, "CarOnTrackY")?)?, 32);
            tiles.insert((x, y));
            heights.push(to_int(get(t, "CarOnTrackZ")?)?);
            let ride = to_int(get(t, "CarOnTrackRide")?)?;
            spot.insert("ride".into(), Value::from(ride));
            let planned = get(t, "FramesToPlay")?;
            let planned = if truthy(planned) { to_int(planned)? } else { frames.len() as i64 };
            let count = if planned == 0 { frames.len() as i64 } else { planned };
            let doubled: Vec<&Value> = frames.iter().chain(frames.iter()).collect();
            let mut ticks = 0;
            for f in &doubled[..slice_end(doubled.len(), count)] {
                ticks += levis_delay(f)?;
            }
            if ticks > 0 {
                let mut cue = Table::new();
                cue.insert("ride".into(), Value::from(ride));
                cue.insert("tiles".into(), json!([x, y, x, y]));
                cue.insert("ticks".into(), Value::from(ticks));
                let mut cars: Vec<(&Value, i64)> = Vec::new();
                for f in frames {
                    for c in items(get(f, "Cars")?)? {
                        if let Some(r) = pyint(get(c, "CarRide")?) {
                            cars.push((c, r));
                        }
                    }
                }
                if !cars.is_empty() {
                    let mut counts: Vec<(i64, usize)> = Vec::new();
                    for (_, r) in &cars {
                        match counts.iter_mut().find(|e| e.0 == *r) {
                            Some(e) => e.1 += 1,
                            None => counts.push((*r, 1)),
                        }
                    }
                    let mut top = counts[0];
                    for e in &counts {
                        if e.1 > top.1 {
                            top = *e;
                        }
                    }
                    let followed = top.0;
                    cue.insert("follow".into(), Value::from(followed));
                    let first_train = cars.iter().find(|(_, r)| *r == followed).map(|(c, _)| get(c, "CarTrain")).transpose()?;
                    if followed != ride {
                        if let Some(train) = first_train.and_then(pyint).filter(|t| *t > 0) {
                            cue.insert("train".into(), Value::from(train));
                        }
                    }
                }
                spot.insert("cue".into(), Value::Object(cue));
            }
        }
        if !tiles.is_empty() {
            heights.sort_unstable();
            spot.insert("tiles".into(), tiles_json(&tiles));
            spot.insert("z".into(), heights.get(heights.len() / 2).map_or(Value::Null, |z| Value::from(*z)));
            spots.push(spot);
        }
    }
    Ok(spots)
}

/// The spot extractor for a companion whose data in park storage says where it animates.
type Extractor = fn(&Value, Option<&Track>) -> Result<Vec<Table>>;

fn spot_data(name: &str) -> Option<(&'static str, Extractor)> {
    match name {
        "Animator" => Some(("Animator", |d, _| animator_spots(d))),
        "AdvancedTrack" => Some(("Oli414.AdvancedTrack", advancedtrack_spots)),
        "AnimationService Spacek" => Some(("AnimationService", |d, _| animationservice_spots(d))),
        "RCTAnimator Runtime" => Some(("Levis.Animations", |d, _| levis_spots(d))),
        _ => None,
    }
}

/// The centre of a tile list.
pub fn centre(tiles: &[(i64, i64)]) -> Result<(f64, f64)> {
    if tiles.is_empty() {
        return Err(Error::value("division by zero"));
    }
    let n = tiles.len() as f64;
    Ok((tiles.iter().map(|t| t.0).sum::<i64>() as f64 / n, tiles.iter().map(|t| t.1).sum::<i64>() as f64 / n))
}

fn name_of(spot: &Table) -> Result<&str> {
    spot.get("name").and_then(Value::as_str).ok_or_else(|| Error::value("a spot needs a name"))
}

/// Spots whose centres are within `distance` tiles become one; each keeps a count of the spots merged
/// into it and their indices (`members`).
pub fn merge_spots(spots: &[Table], distance: f64) -> Result<Vec<Table>> {
    let mut merged: Vec<Table> = Vec::new();
    for (n, spot) in spots.iter().enumerate() {
        let (cx, cy) = centre(&tiles_of(spot)?)?;
        let mut joined = false;
        for m in merged.iter_mut() {
            let (mx, my) = centre(&tiles_of(m)?)?;
            if (mx - cx).abs() <= distance && (my - cy).abs() <= distance {
                let union: BTreeSet<(i64, i64)> = tiles_of(m)?.into_iter().chain(tiles_of(spot)?).collect();
                m.insert("tiles".into(), tiles_json(&union));
                let name = name_of(spot)?.to_owned();
                if !name_of(m)?.split(" / ").any(|part| part == name) {
                    let joined_name = format!("{} / {}", name_of(m)?, name);
                    m.insert("name".into(), Value::from(joined_name));
                }
                for key in ["ride", "z", "cue", "hold", "zoom", "rotation"] {
                    if m.get(key).is_none_or(Value::is_null) {
                        m.insert(key.into(), spot.get(key).cloned().unwrap_or(Value::Null));
                    }
                }
                let count = m.get("count").and_then(Value::as_i64).unwrap_or(0) + 1;
                m.insert("count".into(), Value::from(count));
                if let Some(Value::Array(members)) = m.get_mut("members") {
                    members.push(Value::from(n));
                }
                joined = true;
                break;
            }
        }
        if !joined {
            let mut fresh = spot.clone();
            fresh.insert("tiles".into(), Value::Array(items(&spot["tiles"])?.to_vec()));
            fresh.insert("count".into(), Value::from(1));
            fresh.insert("members".into(), json!([n]));
            merged.push(fresh);
        }
    }
    Ok(merged)
}

/// The inclusive tile box `[x0, y0, x1, y1]` around tiles.
pub fn tile_box(tiles: &[(i64, i64)]) -> Result<[i64; 4]> {
    if tiles.is_empty() {
        return Err(Error::value("min() arg is an empty sequence"));
    }
    let xs = tiles.iter().map(|t| t.0);
    let ys = tiles.iter().map(|t| t.1);
    Ok([
        xs.clone().min().unwrap_or(0),
        ys.clone().min().unwrap_or(0),
        xs.max().unwrap_or(0),
        ys.max().unwrap_or(0),
    ])
}

/// What `animation_spots` is asked: a park's companions, its plugin storage and track, the most spots to
/// keep and the profile's per-animation overrides.
#[derive(Clone, Copy)]
pub struct SpotQuery<'a> {
    pub found: &'a [Companion],
    pub storage: &'a Value,
    pub park_name: &'a str,
    pub track: Option<&'a Track>,
    pub limit: Option<i64>,
    pub overrides: &'a Value,
}

/// Spots for a park's companions, at most `limit` (the ones where most animations meet), in the order
/// found. `overrides` change single animations before they merge; `report` gets one entry per animation.
pub fn animation_spots(defs: &Definitions, query: &SpotQuery<'_>, report: Option<&mut Vec<Value>>) -> Result<Vec<Table>> {
    let SpotQuery { found, storage, park_name, track, limit, overrides } = *query;
    let overrides = if truthy(overrides) { overrides } else { &NULL };
    let mut spots: Vec<Table> = Vec::new();
    let mut entries: Vec<Table> = Vec::new();
    for c in found {
        let name = metadata(&c.code, &c.label)?.name;
        let mut extracted: Vec<Table> = Vec::new();
        if let Some((key, extract)) = spot_data(&name) {
            let data = get(storage, key)?;
            let empty = Value::Object(Map::new());
            extracted.extend(extract(if truthy(data) { data } else { &empty }, track)?);
        }
        if let Some(own) = defs.spots.get(&(name.clone(), park_name.to_owned())) {
            extracted.extend(own.iter().cloned());
        }
        for mut spot in extracted {
            let tiles = tiles_of(&spot)?;
            let mut entry = Table::new();
            entry.insert("companion".into(), Value::from(name.as_str()));
            entry.insert("name".into(), spot.get("name").cloned().ok_or_else(|| Error::value("a spot needs a name"))?);
            entry.insert("box".into(), json!(tile_box(&tiles)?));
            for key in ["z", "ride", "cue"] {
                entry.insert(key.into(), spot.get(key).cloned().unwrap_or(Value::Null));
            }
            let default_off = remove(&mut spot, "off");
            let change: Table = match overrides.get(name_of(&spot)?) {
                None => Table::new(),
                Some(Value::Object(m)) => m.clone(),
                Some(_) => return Err(Error::value("an override is a table")),
            };
            let off = match change.get("off") {
                Some(v) => truthy(v),
                None => default_off.as_ref().is_some_and(truthy),
            };
            if off {
                let by_override = change.get("off").is_some_and(truthy);
                entry.insert("status".into(), Value::from(if by_override { "off" } else { "off by default" }));
                entries.push(entry);
                continue;
            }
            if let Some(h) = change.get("hold") {
                spot.insert("hold".into(), float_value(to_float(h)?));
            }
            for key in ["z", "zoom", "rotation"] {
                if let Some(v) = change.get(key) {
                    spot.insert(key.into(), Value::from(to_int(v)?));
                }
            }
            match change.get("cue") {
                Some(Value::Bool(false)) => {
                    remove(&mut spot, "cue");
                }
                Some(Value::Object(over)) => {
                    let mut cue = match spot.get("cue") {
                        Some(Value::Object(c)) => c.clone(),
                        Some(v) if !truthy(v) => Table::new(),
                        None => Table::new(),
                        Some(_) => return Err(Error::value("a cue is a table")),
                    };
                    cue.extend(over.iter().map(|(k, v)| (k.clone(), v.clone())));
                    if cue.get("follow") == Some(&Value::Bool(false)) {
                        remove(&mut cue, "follow");
                    }
                    spot.insert("cue".into(), Value::Object(cue));
                }
                _ => {}
            }
            if !change.is_empty() {
                entry.insert("changed".into(), Value::Object(change.clone()));
            }
            entry.insert("used".into(), spot.get("cue").cloned().unwrap_or(Value::Null));
            spots.push(spot);
            entry.insert("spot".into(), Value::from(spots.len() - 1));
            entries.push(entry);
        }
    }
    let merged = merge_spots(&spots, 8.0)?;
    let count_of = |i: usize| merged[i].get("count").and_then(Value::as_i64).unwrap_or(0);
    let mut kept: Vec<usize> = (0..merged.len()).collect();
    if let Some(limit) = limit.filter(|l| merged.len() as i64 > *l) {
        kept.sort_by_key(|&i| (-count_of(i), i));
        kept.truncate(slice_end(kept.len(), limit));
        kept.sort_unstable();
    }
    let mut owner: HashMap<usize, usize> = HashMap::new();
    for (i, m) in merged.iter().enumerate() {
        for j in items(&m["members"])? {
            owner.insert(j.as_u64().unwrap_or(0) as usize, i);
        }
    }
    for entry in &mut entries {
        if let Some(spot) = remove(entry, "spot") {
            let i = owner.get(&(spot.as_u64().unwrap_or(0) as usize)).copied().unwrap_or(0);
            let status = if kept.contains(&i) {
                format!("view: {}", name_of(&merged[i])?)
            } else {
                "over the limit (animation_views)".to_owned()
            };
            entry.insert("status".into(), Value::from(status));
        }
    }
    if let Some(report) = report {
        report.extend(entries.into_iter().map(Value::Object));
    }
    Ok(kept.into_iter().map(|i| merged[i].clone()).collect())
}

/// The show definition for a park, checked against its companions.
pub fn find_show(defs: &Definitions, show: &str, found: &[Companion], park_name: &str) -> Result<Value> {
    let Some(definition) = defs.shows.get(show) else {
        let mut known: Vec<&String> = defs.shows.keys().collect();
        known.sort();
        let known: Vec<&str> = known.into_iter().map(String::as_str).collect();
        return Err(Error::value(format!("unknown show '{show}' (known: {})", known.join(", "))));
    };
    let mut names = HashSet::new();
    for c in found {
        names.insert(metadata(&c.code, &c.label)?.name);
    }
    let companion = get(definition, "companion")?;
    if !companion.as_str().is_some_and(|c| names.contains(c)) {
        return Err(Error::value(format!(
            "show '{show}' needs the companion {companion}, which this park doesn't ship"
        )));
    }
    let park = get(definition, "park")?;
    if !park.is_null() && park.as_str() != Some(park_name) {
        return Err(Error::value(format!("show '{show}' is for the park {park}")));
    }
    Ok(definition.clone())
}

/// A file-name friendly form of a plugin name.
pub fn slug(text: &str) -> String {
    let mut s = String::new();
    let mut in_run = false;
    for c in text.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            s.push(c);
            in_run = false;
        } else if !in_run {
            s.push('-');
            in_run = true;
        }
    }
    let s = s.trim_matches('-');
    if s.is_empty() {
        "plugin".to_owned()
    } else {
        s.to_owned()
    }
}

/// A park as `build` needs it.
#[derive(Debug, Clone)]
pub struct BuildPark {
    pub companions: Vec<Companion>,
    pub saved_name: String,
    pub map_size: [Value; 2],
    /// Per companion name: the settings merged into its park entry.
    pub companion_settings: Table,
    pub companion_camera: bool,
}

struct Built {
    label: String,
    code: String,
    parks: Vec<Table>,
    camera: bool,
    meta: Meta,
}

/// What `build` wrote for one companion: its file, its metadata and the parks that use it.
#[derive(Debug, Clone)]
pub struct Written {
    pub file: String,
    pub meta: Meta,
    pub parks: Vec<String>,
}

/// Writes one plugin file per distinct companion into `out_dir`, replacing what was there.
pub fn build(defs: &Definitions, parks: &[BuildPark], out_dir: &Path, debug: bool, host_file: &Path) -> Result<Vec<Written>> {
    fs::create_dir_all(out_dir)?;
    for old in fs::read_dir(out_dir)? {
        let name = old?.file_name().to_string_lossy().into_owned();
        if name.starts_with(FILE_PREFIX) && name.ends_with(".js") {
            fs::remove_file(out_dir.join(&name))?;
        }
    }
    let mut by_code: Vec<Built> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for park in parks {
        for c in &park.companions {
            let digest = Sha1::digest(c.code.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
            let at = match index.get(&digest) {
                Some(&at) => at,
                None => {
                    by_code.push(Built {
                        label: c.label.clone(),
                        code: c.code.clone(),
                        parks: Vec::new(),
                        camera: false,
                        meta: metadata(&c.code, &c.label)?,
                    });
                    index.insert(digest, by_code.len() - 1);
                    by_code.len() - 1
                }
            };
            let item = &mut by_code[at];
            let mut entry = Table::new();
            entry.insert("name".into(), Value::from(park.saved_name.as_str()));
            entry.insert("size".into(), json!({"x": park.map_size[0], "y": park.map_size[1]}));
            if let Some(settings) = park.companion_settings.get(&item.meta.name) {
                let settings = settings.as_object().ok_or_else(|| Error::value("settings is not a table"))?;
                entry.extend(settings.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            item.parks.push(entry);
            item.camera = item.camera || park.companion_camera;
        }
    }
    if !by_code.is_empty() && !host_file.exists() {
        return Err(Error::value("plugin/dist/companion-host.js missing; build the plugin (npm run build in plugin/)"));
    }
    let strict = regex(r#"^\s*"use strict";\s*"#);
    let mut written = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    for item in &by_code {
        let meta = &item.meta;
        let base = format!("{FILE_PREFIX}{}", slug(&meta.name));
        let mut file_name = format!("{base}.js");
        let mut n = 2;
        while used.contains(&file_name) {
            file_name = format!("{base}-{n}.js");
            n += 1;
        }
        used.insert(file_name.clone());
        let mut config = Table::new();
        config.insert("name".into(), Value::from(meta.name.as_str()));
        config.insert("version".into(), Value::from(meta.version.as_str()));
        config.insert("file".into(), Value::from(item.label.as_str()));
        config.insert("targetApiVersion".into(), json!(meta.target_api_version));
        config.insert("parks".into(), Value::Array(item.parks.iter().cloned().map(Value::Object).collect()));
        config.insert("camera".into(), Value::Bool(item.camera));
        config.insert("debug".into(), Value::Bool(debug));
        let mut shows = Table::new();
        for (k, v) in &defs.shows {
            if get(v, "companion")?.as_str() == Some(meta.name.as_str()) {
                shows.insert(k.clone(), get(v, "steps")?.clone());
            }
        }
        if !shows.is_empty() {
            config.insert("showAction".into(), Value::from(show_action(&meta.name)));
            config.insert("shows".into(), Value::Object(shows));
        }
        let host_text = String::from_utf8(fs::read(host_file)?).map_err(|e| Error::value(e.to_string()))?;
        let host = strict.replace(&host_text, "");
        let text = format!(
            "// Generated by tools/mksequence.py: {} ({} {}) for the RCT Screensaver title screen.\n\
             // The companion's code is its author's, under its own license; not part of this repository.\n\
             {}\nRCTScreensaverCompanionHost({}, function (registerPlugin, context, ui, park, console, map) {{\n{}\n}});\n",
            item.label,
            meta.name,
            meta.version,
            host,
            pyjson::dumps(&Value::Object(config)),
            item.code
        );
        fs::write(out_dir.join(&file_name), text)?;
        written.push(Written {
            file: file_name,
            meta: meta.clone(),
            parks: item.parks.iter().filter_map(|p| p.get("name").and_then(Value::as_str).map(str::to_owned)).collect(),
        });
    }
    Ok(written)
}
