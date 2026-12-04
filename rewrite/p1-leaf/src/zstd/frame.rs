use super::block::{self, FrameState};
use super::{byte_at, le_value, window, ZstdError};

const FRAME_MAGIC: u64 = 0xFD2F_B528;
const SKIPPABLE_MAGIC: u64 = 0x184D_2A50;

/// Decompresses one or more concatenated zstd frames, skipping skippable frames.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, ZstdError> {
    let mut result = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let magic = le_value(window(data, pos, 4));
        if magic & 0xFFFF_FFF0 == SKIPPABLE_MAGIC {
            let len = le_value(window(data, pos + 4, 4)) as usize;
            pos = pos.saturating_add(8).saturating_add(len);
            continue;
        }
        if magic != FRAME_MAGIC {
            return Err(ZstdError::NotZstd);
        }
        pos = decode_frame(data, pos, &mut result)?;
    }
    Ok(result)
}

/// Decodes the frame starting at `from` onto `result`; returns where the next frame would start.
fn decode_frame(data: &[u8], from: usize, result: &mut Vec<u8>) -> Result<usize, ZstdError> {
    let descriptor = byte_at(data, from + 4)?;
    let single_segment = descriptor & 0x20 != 0;
    if descriptor & 8 != 0 {
        return Err(ZstdError::ReservedHeaderBit);
    }
    let mut pos = from + 5;
    if !single_segment {
        pos += 1;
    }
    let dictionary_len = [0, 1, 2, 4][usize::from(descriptor & 3)];
    if le_value(window(data, pos, dictionary_len)) != 0 {
        return Err(ZstdError::Dictionary);
    }
    pos += dictionary_len;
    pos += [usize::from(single_segment), 2, 4, 8][usize::from(descriptor >> 6)];

    let mut state = FrameState::new();
    let mut out = Vec::new();
    loop {
        // Past the end the reference reads zero headers forever; that cannot be matched.
        if pos >= data.len() {
            return Err(ZstdError::Truncated);
        }
        let header = le_value(window(data, pos, 3));
        pos += 3;
        let last = header & 1 != 0;
        let size = (header >> 3) as usize;
        match (header >> 1) & 3 {
            // A raw block cut short by the end of the input yields what is there.
            0 => {
                out.extend_from_slice(window(data, pos, size));
                pos += size;
            }
            1 => {
                out.resize(out.len() + size, byte_at(data, pos)?);
                pos += 1;
            }
            2 => {
                block::decode(data, pos, pos + size, &mut state, &mut out)?;
                pos += size;
            }
            _ => return Err(ZstdError::ReservedBlockType),
        }
        if last {
            break;
        }
    }
    if descriptor & 4 != 0 {
        pos += 4;
    }
    result.extend_from_slice(&out);
    Ok(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(blocks: &[u8], descriptor: u8) -> Vec<u8> {
        let mut f = vec![0x28, 0xB5, 0x2F, 0xFD, descriptor];
        f.extend_from_slice(blocks);
        f
    }

    #[test]
    fn empty_input_is_empty_output() {
        assert_eq!(decompress(&[]), Ok(Vec::new()));
    }

    #[test]
    fn raw_block_and_skippable_frame() {
        let mut data = vec![0x50, 0x2A, 0x4D, 0x18, 2, 0, 0, 0, 9, 9];
        // single segment, 1-byte content size, last raw block of 3 bytes
        data.extend(frame(&[3, 0x19, 0, 0, b'a', b'b', b'c'], 0x20));
        assert_eq!(decompress(&data).as_deref(), Ok(&b"abc"[..]));
    }

    #[test]
    fn rle_block() {
        let data = frame(&[3, 0x23, 0, 0, b'z'], 0x20);
        assert_eq!(decompress(&data).as_deref(), Ok(&b"zzzz"[..]));
    }

    #[test]
    fn compressed_block_with_only_literals() {
        // raw literals (5 bytes) followed by zero sequences
        let data = frame(&[0, 0x3D, 0, 0, 0x28, b'h', b'e', b'l', b'l', b'o', 0], 0x20);
        assert_eq!(decompress(&data).as_deref(), Ok(&b"hello"[..]));
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(decompress(b"nope"), Err(ZstdError::NotZstd));
        assert_eq!(decompress(&frame(&[], 0x28)), Err(ZstdError::ReservedHeaderBit));
        assert_eq!(decompress(&frame(&[0, 7, 0, 0], 0x20)), Err(ZstdError::ReservedBlockType));
        assert_eq!(decompress(&frame(&[], 0x20)), Err(ZstdError::Truncated));
    }

    #[test]
    fn never_panics_on_noise() {
        let mut seed = 12345u32;
        for len in 0..200 {
            let mut data = frame(&[], 0x20);
            for _ in 0..len {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                data.push((seed >> 24) as u8);
            }
            let _ = decompress(&data);
        }
    }
}
