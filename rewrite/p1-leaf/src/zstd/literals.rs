use super::huffman::HuffmanTable;
use super::{byte_at, le_value, window, ZstdError};

/// Decodes the literals section at `data[from..]`; also returns the section's length.
pub(crate) fn read(
    data: &[u8],
    from: usize,
    huffman: &mut Option<HuffmanTable>,
) -> Result<(Vec<u8>, usize), ZstdError> {
    let first = byte_at(data, from)?;
    let kind = first & 3;
    let format = (first >> 2) & 3;
    let low = usize::from(first >> 4);
    if kind < 2 {
        let (count, head) = match format {
            0 | 2 => (usize::from(first >> 3), 1),
            1 => (low + (usize::from(byte_at(data, from + 1)?) << 4), 2),
            _ => {
                let mid = usize::from(byte_at(data, from + 1)?) << 4;
                (low + mid + (usize::from(byte_at(data, from + 2)?) << 12), 3)
            }
        };
        if kind == 0 {
            // A raw run cut short by the end of the input yields what is there.
            return Ok((window(data, from + head, count).to_vec(), head + count));
        }
        let value = byte_at(data, from + head)?;
        return Ok((vec![value; count], head + 1));
    }
    let packed = le_value(window(data, from, 5));
    let field = |shift: u32, width: u32| ((packed >> shift) & ((1 << width) - 1)) as usize;
    let (count, csize, head, streams) = match format {
        0 => (field(4, 10), field(14, 10), 3, 1),
        1 => (field(4, 10), field(14, 10), 3, 4),
        2 => (field(4, 14), field(18, 14), 4, 4),
        _ => (field(4, 18), field(22, 18), 5, 4),
    };
    let mut cursor = from + head;
    let end = cursor + csize;
    if kind == 2 {
        let (table, used) = HuffmanTable::read(data, cursor)?;
        *huffman = Some(table);
        cursor += used;
    }
    let table = huffman.as_ref().ok_or(ZstdError::TreelessWithoutTable)?;
    let mut out = Vec::with_capacity(count);
    if streams == 1 {
        table.decode_stream(data, cursor, end, count, &mut out)?;
    } else {
        // Jump table: three 16-bit sizes; a short read leaves the missing bytes as zero.
        let mut sizes: Vec<i64> =
            (0..3).map(|i| le_value(window(data, cursor + 2 * i, 2)) as i64).collect();
        cursor += 6;
        let used: i64 = sizes.iter().sum();
        sizes.push(end as i64 - cursor as i64 - used);
        let each = count.div_ceil(4);
        for (i, &size) in sizes.iter().enumerate() {
            let wanted = if i < 3 { each } else { count.saturating_sub(3 * each) };
            // A negative size lands before the start and is rejected like an empty stream.
            let stream_end = usize::try_from(cursor as i64 + size).unwrap_or(0);
            table.decode_stream(data, cursor, stream_end, wanted, &mut out)?;
            cursor = stream_end;
        }
    }
    Ok((out, head + csize))
}
