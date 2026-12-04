use serde::ser::{Serialize, SerializeMap, Serializer};

use super::cursor::Cursor;
use super::error::{ParkError, Result};
use super::tiles::hex_sha256;

const TYPE_NAMES: &[&str] = &[
    "ride", "smallScenery", "largeScenery", "walls", "banners", "paths", "pathAdditions", "sceneryGroup",
    "parkEntrance", "water", "scenarioMeta", "terrainSurface", "terrainEdge", "station", "music",
    "footpathSurface", "footpathRailings", "audio", "peepNames", "peepAnimations", "climate",
];
const DESCRIPTOR_EMPTY: u32 = 0;
const DESCRIPTOR_DAT: u32 = 1;
const DESCRIPTOR_JSON: u32 = 2;
const DAT_RECORD: u64 = 16;

fn type_name(index: u32) -> String {
    TYPE_NAMES.get(index as usize).map_or_else(|| index.to_string(), |n| (*n).to_owned())
}

/// Python's `str.rstrip()` whitespace, restricted to Latin-1 (the only characters a byte decode gives).
fn is_py_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | '\x1c'..='\x1f' | ' ' | '\u{85}' | '\u{a0}')
}

/// The 8-byte DAT name inside a 16-byte record, decoded as Latin-1 without trailing blanks.
fn dat_name(record: &[u8]) -> String {
    let name = record.get(4..12.min(record.len())).unwrap_or_default();
    name.iter().map(|&b| char::from(b)).collect::<String>().trim_end_matches(is_py_space).to_owned()
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectRef {
    Dat { name: String, flags: u32 },
    Json { identifier: String, version: String },
}

impl ObjectRef {
    pub fn identifier(&self) -> &str {
        match self {
            ObjectRef::Dat { name, .. } => name,
            ObjectRef::Json { identifier, .. } => identifier,
        }
    }
}

impl Serialize for ObjectRef {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            ObjectRef::Dat { name, flags } => ("dat", name, flags).serialize(s),
            ObjectRef::Json { identifier, version } => ("json", identifier, version).serialize(s),
        }
    }
}

/// Object lists by type name, in first-seen order; a repeated type replaces its list.
#[derive(Debug, Default)]
pub struct ObjectTable(pub Vec<(String, Vec<ObjectRef>)>);

impl ObjectTable {
    fn set(&mut self, name: String, list: Vec<ObjectRef>) {
        match self.0.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = list,
            None => self.0.push((name, list)),
        }
    }

    pub fn of_type(&self, name: &str) -> &[ObjectRef] {
        self.0.iter().find(|(n, _)| n == name).map_or(&[], |(_, list)| list)
    }
}

impl Serialize for ObjectTable {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (name, list) in &self.0 {
            map.serialize_entry(name, list)?;
        }
        map.end()
    }
}

/// The group count is read through a 16-bit mask.
fn group_count(cur: &mut Cursor<'_>) -> Result<u32> {
    Ok(cur.u32()? & 0xFFFF)
}

pub fn parse(mut cur: Cursor<'_>) -> Result<ObjectTable> {
    let mut table = ObjectTable::default();
    for _ in 0..group_count(&mut cur)? {
        let type_index = cur.u32()?;
        let entries = cur.u32()?;
        let mut list = Vec::new();
        for _ in 0..entries {
            match cur.u32()? {
                DESCRIPTOR_DAT => {
                    let record = cur.take(DAT_RECORD);
                    // Only the flags word needs a full four bytes; the name takes what is there.
                    let flags = record.get(..4).ok_or(ParkError::Truncated)?;
                    let flags = u32::from_le_bytes([flags[0], flags[1], flags[2], flags[3]]);
                    list.push(ObjectRef::Dat { name: dat_name(record), flags });
                }
                DESCRIPTOR_JSON => {
                    let identifier = cur.string()?;
                    let version = cur.string()?;
                    list.push(ObjectRef::Json { identifier, version });
                }
                DESCRIPTOR_EMPTY => {}
                other => return Err(ParkError::UnknownDescriptorKind(other)),
            }
        }
        table.set(type_name(type_index), list);
    }
    Ok(table)
}

/// Byte span of a JSON descriptor's identifier (NUL excluded).
#[derive(Debug, serde::Serialize)]
pub struct DescriptorSpan(pub String, pub String, pub usize, pub usize);

pub fn spans(mut cur: Cursor<'_>) -> Result<Vec<DescriptorSpan>> {
    let mut out = Vec::new();
    for _ in 0..group_count(&mut cur)? {
        let type_index = cur.u32()?;
        for _ in 0..cur.u32()? {
            match cur.u32()? {
                DESCRIPTOR_DAT => cur.skip(DAT_RECORD),
                DESCRIPTOR_JSON => {
                    let start = cur.position();
                    let identifier = cur.string()?;
                    out.push(DescriptorSpan(type_name(type_index), identifier, start, cur.position() - 1));
                    cur.string()?;
                }
                DESCRIPTOR_EMPTY => {}
                other => return Err(ParkError::UnknownDescriptorKind(other)),
            }
        }
    }
    Ok(out)
}

/// A packed object: `dat` or `parkobj`, its name and declared size.
#[derive(Debug, serde::Serialize)]
pub struct PackedObject(pub &'static str, pub String, pub u32);

pub fn packed(mut cur: Cursor<'_>) -> Result<Vec<PackedObject>> {
    let mut out = Vec::new();
    for _ in 0..cur.u32()? {
        if cur.u32()? == 0 {
            let record = cur.take(DAT_RECORD);
            let size = cur.u32()?;
            cur.skip(size.into());
            out.push(PackedObject("dat", dat_name(record), size));
        } else {
            let identifier = cur.string()?;
            let size = cur.u32()?;
            cur.skip(size.into());
            out.push(PackedObject("parkobj", identifier, size));
        }
    }
    Ok(out)
}

/// Identifier (none for DAT), entry start and end, data length and data digest.
#[derive(Debug, serde::Serialize)]
pub struct PackedSpan(pub Option<String>, pub usize, pub usize, pub usize, pub String);

pub fn packed_spans(mut cur: Cursor<'_>) -> Result<Vec<PackedSpan>> {
    let mut out = Vec::new();
    for _ in 0..cur.u32()? {
        let start = cur.position();
        let identifier = if cur.u32()? == 0 {
            cur.skip(DAT_RECORD);
            None
        } else {
            Some(cur.string()?)
        };
        let size = cur.u32()?;
        let end = cur.position().saturating_add(size as usize);
        let data = cur.take(size.into());
        out.push(PackedSpan(identifier, start, end, data.len(), hex_sha256(data)));
    }
    Ok(out)
}
