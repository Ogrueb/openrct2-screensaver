//! A minimal RGBA PNG writer (8 bits, no interlace, filter 0).

use flate2::{write::ZlibEncoder, Compression, Crc};
use std::io::Write;

pub type Pixel = [u8; 4];
pub type Image = Vec<Vec<Pixel>>;

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

pub fn encode(rows: &[Vec<Pixel>]) -> Vec<u8> {
    let h = rows.len();
    let w = rows.first().map_or(0, Vec::len);
    let mut raw = Vec::with_capacity(h * (w * 4 + 1));
    for r in rows {
        raw.push(0);
        raw.extend(r.iter().flatten());
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
    let packed = z.write_all(&raw).and_then(|_| z.finish()).unwrap_or_default();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&(w as u32).to_be_bytes());
    header.extend_from_slice(&(h as u32).to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &packed);
    chunk(&mut out, b"IEND", &[]);
    out
}
