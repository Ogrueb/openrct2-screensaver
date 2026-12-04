use std::collections::BTreeMap;

use serde::Serialize;

use super::container::{Header, ParkFile};
use super::error::Result;
use super::objects::{self, ObjectRef};
use super::plugin_json;
use super::sections::{self, ParkInfo, Preview, Scenario};
use super::tiles::{self, TileStats};
use super::vehicles;

const SHIPPED_PREFIXES: [&str; 10] =
    ["rct1.", "rct1aa.", "rct1ll.", "rct1beta.", "rct2.", "rct2ww.", "rct2tt.", "openrct2.", "official.", "toonies."];
const CHUNK_NAMES: [(u32, &str); 18] = [
    (1, "authoring"),
    (2, "objects"),
    (3, "scenario"),
    (4, "general"),
    (5, "climate"),
    (6, "park"),
    (8, "research"),
    (9, "notifications"),
    (0x20, "interface"),
    (0x30, "tiles"),
    (0x31, "entities"),
    (0x32, "rides"),
    (0x33, "banners"),
    (0x36, "cheats"),
    (0x37, "restrictedObjects"),
    (0x38, "pluginStorage"),
    (0x39, "preview"),
    (0x80, "packedObjects"),
];

fn chunk_name(id: u32) -> String {
    CHUNK_NAMES.iter().find(|(k, _)| *k == id).map_or_else(|| format!("{id:#x}"), |(_, n)| (*n).to_owned())
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum ParkSection {
    Info(ParkInfo),
    Failed(String),
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum PluginStorage {
    Sizes(BTreeMap<String, usize>),
    Unparsed(String),
}

#[derive(Serialize)]
pub struct KindCounts {
    pub dat: usize,
    pub json: usize,
}

#[derive(Serialize)]
pub struct PackedTotals {
    pub count: usize,
    pub dat: usize,
    pub parkobj: usize,
    pub bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectsSection {
    pub objects: BTreeMap<String, KindCounts>,
    pub objects_total: usize,
    pub packed_objects: PackedTotals,
    pub dat_objects_total: usize,
    pub json_not_shipped_not_packed: Vec<String>,
    pub music_objects: Vec<String>,
    pub audio_objects: Vec<String>,
    pub packed_sample: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub file: String,
    pub header: Header,
    pub chunks: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario: Option<Scenario>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub park: Option<ParkSection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rides: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_entity_group: Option<(&'static str, u32)>,
    #[serde(flatten)]
    pub objects: Option<ObjectsSection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_storage: Option<PluginStorage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiles: Option<TileStats>,
}

fn objects_section(file: &ParkFile, cursor: super::cursor::Cursor<'_>) -> Result<ObjectsSection> {
    let table = objects::parse(cursor)?;
    let packed = match file.chunk(0x80) {
        Some(cur) => objects::packed(cur)?,
        None => Vec::new(),
    };
    let packed_names: Vec<&str> = packed.iter().map(|p| p.1.as_str()).collect();
    let mut objects = BTreeMap::new();
    let mut unshipped = Vec::new();
    for (kind, list) in &table.0 {
        if list.is_empty() {
            continue;
        }
        let json = list.iter().filter(|e| matches!(e, ObjectRef::Json { .. })).count();
        objects.insert(kind.clone(), KindCounts { dat: list.len() - json, json });
        for entry in list {
            if let ObjectRef::Json { identifier, .. } = entry {
                if !SHIPPED_PREFIXES.iter().any(|p| identifier.starts_with(p)) && !packed_names.contains(&identifier.as_str())
                {
                    unshipped.push(identifier.clone());
                }
            }
        }
    }
    let names = |kind: &str| table.of_type(kind).iter().map(|e| e.identifier().to_owned()).collect();
    Ok(ObjectsSection {
        objects_total: table.0.iter().map(|(_, list)| list.len()).sum(),
        dat_objects_total: objects.values().map(|c| c.dat).sum(),
        objects,
        packed_objects: PackedTotals {
            count: packed.len(),
            dat: packed.iter().filter(|p| p.0 == "dat").count(),
            parkobj: packed.iter().filter(|p| p.0 == "parkobj").count(),
            bytes: packed.iter().map(|p| u64::from(p.2)).sum(),
        },
        json_not_shipped_not_packed: unshipped,
        music_objects: names("music"),
        audio_objects: names("audio"),
        packed_sample: packed.iter().take(8).map(|p| p.1.clone()).collect(),
    })
}

pub fn build(file: &ParkFile, name: &str) -> Result<Report> {
    let version = file.header.target;
    let scenario = file.chunk(3).map(sections::scenario).transpose()?;
    // The park chunk's failure is recorded rather than raised.
    let park = file.chunk(6).map(|cur| match sections::park(cur, version) {
        Ok(info) => ParkSection::Info(info),
        Err(e) => ParkSection::Failed(format!("parse error: {e}")),
    });
    let preview = file.chunk(0x39).map(sections::preview).transpose()?;
    let rides = file.chunk(0x32).map(|mut cur| cur.array_header().map(|h| h.count)).transpose()?;
    let first_entity_group = file.chunk(0x31).map(|mut cur| vehicles::first_group(&mut cur)).transpose()?;
    let objects = file.chunk(2).map(|cur| objects_section(file, cur)).transpose()?;
    let plugin_storage = file
        .chunk(0x38)
        .map(|mut cur| {
            let text = cur.string()?;
            Ok::<_, super::error::ParkError>(match plugin_json::member_lengths(&text) {
                Some(members) => PluginStorage::Sizes(members.into_iter().collect()),
                None => PluginStorage::Unparsed(format!("unparsed ({} bytes)", text.chars().count())),
            })
        })
        .transpose()?;
    let tiles = file.chunk(0x30).map(tiles::stats).transpose()?;
    Ok(Report {
        file: name.to_owned(),
        header: file.header,
        chunks: file.chunks.iter().map(|(id, entry)| (chunk_name(*id), entry.length)).collect(),
        scenario,
        park,
        preview,
        rides,
        first_entity_group,
        objects,
        plugin_storage,
        tiles,
    })
}

