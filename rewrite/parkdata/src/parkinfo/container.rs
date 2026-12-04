//! Rebuilding a `.park` file and reading a download's `.parkobj`.

use std::io::{Cursor, Read, Write};

use flate2::write::GzEncoder;
use flate2::Compression;
use parkread::park::ParkFile;
use serde_json::Value;

use crate::error::{Error, Result};

/// OpenRCT2's park checksum: 64-bit FNV-1a over little-endian 8-byte words, the last partial word
/// zero-padded, as the 8 bytes stored in the header.
pub fn fnv1a(data: &[u8]) -> [u8; 8] {
    const PRIME: u64 = 0x0100_0000_01B3;
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    let mut words = data.chunks_exact(8);
    for word in &mut words {
        let mut w = [0u8; 8];
        w.copy_from_slice(word);
        h = (h ^ u64::from_le_bytes(w)).wrapping_mul(PRIME);
    }
    let rest = words.remainder();
    if !rest.is_empty() {
        let mut w = [0u8; 8];
        w[..rest.len()].copy_from_slice(rest);
        h = (h ^ u64::from_le_bytes(w)).wrapping_mul(PRIME);
    }
    h.to_le_bytes()
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).ok_or(Error::Park(parkread::park::ParkError::Truncated))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn u64_at(data: &[u8], at: usize) -> Result<u64> {
    let bytes = data.get(at..at + 8).ok_or(Error::Park(parkread::park::ParkError::Truncated))?;
    let mut b = [0u8; 8];
    b.copy_from_slice(bytes);
    Ok(u64::from_le_bytes(b))
}

/// A copy of the `.park` file `data` with chunks replaced (`replace`: chunk id and new bytes), gzipped,
/// its chunk table and checksum rebuilt.
pub fn save(data: &[u8], replace: &[(u32, Vec<u8>)]) -> Result<Vec<u8>> {
    let file = ParkFile::parse(data)?;
    let body = file.body();
    let (magic, target, min, count) = (u32_at(data, 0)?, u32_at(data, 4)?, u32_at(data, 8)?, u32_at(data, 12)?);
    // The table as a dict would hold it: first position of an id, its last entry.
    let mut table: Vec<(u32, u64, u64)> = Vec::new();
    for i in 0..count as usize {
        let at = 64 + 20 * i;
        let (id, start, length) = (u32_at(data, at)?, u64_at(data, at + 4)?, u64_at(data, at + 12)?);
        match table.iter().position(|e| e.0 == id) {
            Some(p) => table[p] = (id, start, length),
            None => table.push((id, start, length)),
        }
    }
    table.sort_by_key(|e| e.1);
    let mut new_body = Vec::new();
    let mut entries = Vec::new();
    for (id, start, length) in &table {
        let part: Vec<u8> = match replace.iter().rev().find(|r| r.0 == *id) {
            Some(r) => r.1.clone(),
            None => slice(body, *start, *length).to_vec(),
        };
        entries.extend_from_slice(&id.to_le_bytes());
        entries.extend_from_slice(&(new_body.len() as u64).to_le_bytes());
        entries.extend_from_slice(&(part.len() as u64).to_le_bytes());
        new_body.extend_from_slice(&part);
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
    encoder.write_all(&new_body)?;
    let packed = encoder.finish()?;
    let mut out = Vec::new();
    out.extend_from_slice(&magic.to_le_bytes());
    out.extend_from_slice(&target.to_le_bytes());
    out.extend_from_slice(&min.to_le_bytes());
    out.extend_from_slice(&(table.len() as u32).to_le_bytes());
    out.extend_from_slice(&(new_body.len() as u64).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&fnv1a(&new_body));
    out.resize(64, 0);
    out.extend_from_slice(&entries);
    out.extend_from_slice(&packed);
    Ok(out)
}

/// `body[start:start + length]` with Python's clamping.
fn slice(body: &[u8], start: u64, length: u64) -> &[u8] {
    let begin = usize::try_from(start).unwrap_or(usize::MAX).min(body.len());
    let end = usize::try_from(start.saturating_add(length)).unwrap_or(usize::MAX).min(body.len());
    &body[begin..end.max(begin)]
}

/// The `object.json` of a `.parkobj` (a zip).
pub fn parkobj_json(blob: &[u8]) -> Result<Value> {
    let mut zip = zip::ZipArchive::new(Cursor::new(blob))?;
    let mut raw = Vec::new();
    zip.by_name("object.json")?.read_to_end(&mut raw)?;
    let text = std::str::from_utf8(&raw).map_err(|e| Error::Json(e.to_string()))?;
    Ok(serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))?)
}
