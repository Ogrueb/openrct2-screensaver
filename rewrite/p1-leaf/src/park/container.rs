use std::collections::BTreeMap;

use serde::Serialize;

use super::cursor::Cursor;
use super::error::{ParkError, Result};
use super::gzip;
use crate::zstd;

const MAGIC: u32 = 0x4B52_4150;
const CHUNK_TABLE_START: u64 = 64;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub target: u32,
    pub min: u32,
    pub file_size: usize,
    pub uncompressed: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ChunkEntry {
    pub offset: u64,
    pub length: u64,
}

/// A container with its chunk table and its decompressed body.
pub struct ParkFile {
    pub header: Header,
    pub chunks: BTreeMap<u32, ChunkEntry>,
    body: Vec<u8>,
}

impl ParkFile {
    pub fn parse(data: &[u8]) -> Result<ParkFile> {
        let mut head = Cursor::at(data, 0);
        if head.u32()? != MAGIC {
            return Err(ParkError::NotAPark);
        }
        let target = head.u32()?;
        let min = head.u32()?;
        let chunk_count = head.u32()?;
        let uncompressed = head.u64()?;
        let compression = head.u32()?;
        let stored_size = head.u64()?;
        let mut table = Cursor::at(data, CHUNK_TABLE_START);
        let mut chunks = BTreeMap::new();
        for _ in 0..chunk_count {
            let id = table.u32()?;
            let offset = table.u64()?;
            let length = table.u64()?;
            chunks.insert(id, ChunkEntry { offset, length });
        }
        let stored = table.take(stored_size);
        let body = match compression {
            1 => gzip::decompress(stored)?,
            2 => zstd::decompress(stored)?,
            _ => stored.to_vec(), // any other value leaves the body as stored
        };
        Ok(ParkFile {
            header: Header { target, min, file_size: data.len(), uncompressed },
            chunks,
            body,
        })
    }

    /// The decompressed body the chunk offsets point into.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// A cursor at the start of chunk `id`; it is not bounded by the chunk's length.
    pub fn chunk(&self, id: u32) -> Option<Cursor<'_>> {
        self.chunks.get(&id).map(|entry| Cursor::at(&self.body, entry.offset))
    }
}
