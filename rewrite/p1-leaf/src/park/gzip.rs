use flate2::{Crc, Decompress, FlushDecompress, Status};

use super::error::{ParkError, Result};

const MAGIC: [u8; 2] = [0x1f, 0x8b];
const FLAG_HEADER_CRC: u8 = 2;
const FLAG_EXTRA: u8 = 4;
const FLAG_NAME: u8 = 8;
const FLAG_COMMENT: u8 = 16;

/// Length of a gzip member's header, or an error if it is short or not gzip.
fn header_len(data: &[u8]) -> Result<usize> {
    if data.get(..2) != Some(&MAGIC[..]) {
        return Err(ParkError::Gzip("not a gzip member"));
    }
    let fixed = data.get(..10).ok_or(ParkError::Gzip("short header"))?;
    if fixed[2] != 8 {
        return Err(ParkError::Gzip("unknown compression method"));
    }
    let flags = fixed[3];
    let mut pos = 10usize;
    if flags & FLAG_EXTRA != 0 {
        let xlen = data.get(pos..pos + 2).ok_or(ParkError::Gzip("short header"))?;
        pos += 2 + usize::from(u16::from_le_bytes([xlen[0], xlen[1]]));
        if pos > data.len() {
            return Err(ParkError::Gzip("short header"));
        }
    }
    for flag in [FLAG_NAME, FLAG_COMMENT] {
        if flags & flag != 0 {
            // A missing terminator just ends the field at the end of the data.
            let rest = data.get(pos..).unwrap_or_default();
            pos += rest.iter().position(|&b| b == 0).map_or(rest.len(), |n| n + 1);
        }
    }
    if flags & FLAG_HEADER_CRC != 0 {
        pos += 2;
        if pos > data.len() {
            return Err(ParkError::Gzip("short header"));
        }
    }
    Ok(pos)
}

/// Inflates one raw deflate stream, returning its output and how many input bytes it used.
fn inflate(input: &[u8]) -> Result<(Vec<u8>, usize)> {
    let mut state = Decompress::new(false);
    let mut out = Vec::with_capacity(input.len().saturating_mul(3).max(4096));
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.len().max(4096));
        }
        let (read_before, written_before) = (state.total_in(), out.len());
        let used = usize::try_from(read_before).unwrap_or(usize::MAX);
        let status = state
            .decompress_vec(input.get(used..).unwrap_or_default(), &mut out, FlushDecompress::None)
            .map_err(|_| ParkError::Gzip("corrupt deflate data"))?;
        if status == Status::StreamEnd {
            return Ok((out, usize::try_from(state.total_in()).unwrap_or(usize::MAX)));
        }
        if state.total_in() == read_before && out.len() == written_before {
            return Err(ParkError::Gzip("stream ends early"));
        }
    }
}

/// All members of a gzip file, concatenated; zero bytes between or after members are skipped.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let skip = header_len(rest)?;
        let (member, used) = inflate(&rest[skip..])?;
        let trailer = rest[skip + used..].get(..8).ok_or(ParkError::Gzip("missing trailer"))?;
        let mut crc = Crc::new();
        crc.update(&member);
        let stored_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        let stored_len = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
        if stored_crc != crc.sum() {
            return Err(ParkError::Gzip("crc mismatch"));
        }
        if stored_len != member.len() as u32 {
            return Err(ParkError::Gzip("length mismatch"));
        }
        result.extend_from_slice(&member);
        let after = &rest[skip + used + 8..];
        rest = &after[after.iter().take_while(|&&b| b == 0).count()..];
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    fn member(data: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn several_members_and_zero_padding() {
        let mut file = member(b"hello");
        file.extend([0, 0, 0]);
        file.extend(member(b"world"));
        file.push(0);
        assert_eq!(decompress(&file).unwrap(), b"helloworld");
        assert!(decompress(b"").unwrap().is_empty());
    }

    #[test]
    fn rejects_what_python_rejects() {
        let good = member(b"hello");
        let mut bad_crc = good.clone();
        let n = bad_crc.len();
        bad_crc[n - 8] ^= 1;
        let mut trailing = good.clone();
        trailing.extend(b"xyz");
        let mut leading_zero = vec![0];
        leading_zero.extend(&good);
        for file in [bad_crc, trailing, leading_zero, good[..good.len() - 3].to_vec(), vec![0x1f]] {
            assert!(decompress(&file).is_err());
        }
    }
}
