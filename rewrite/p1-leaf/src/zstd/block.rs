use super::bits::BackBits;
use super::fse::{Code, FseTable};
use super::huffman::HuffmanTable;
use super::literals;
use super::{byte_at, ZstdError};

/// (baseline, extra bits) for literal-length codes.
const LITERAL_LENGTH_CODES: [(u32, u32); 36] = [
    (0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 0), (12, 0),
    (13, 0), (14, 0), (15, 0), (16, 1), (18, 1), (20, 1), (22, 1), (24, 2), (28, 2), (32, 3), (40, 3), (48, 4),
    (64, 6), (128, 7), (256, 8), (512, 9), (1024, 10), (2048, 11), (4096, 12), (8192, 13), (16384, 14),
    (32768, 15), (65536, 16),
];

/// (baseline, extra bits) for match-length codes.
const MATCH_LENGTH_CODES: [(u32, u32); 53] = {
    let tail = [
        (35, 1), (37, 1), (39, 1), (41, 1), (43, 2), (47, 2), (51, 3), (59, 3), (67, 4), (83, 4), (99, 5),
        (131, 7), (259, 8), (515, 9), (1027, 10), (2051, 11), (4099, 12), (8195, 13), (16387, 14),
        (32771, 15), (65539, 16),
    ];
    let mut codes = [(0, 0); 53];
    let mut i = 0;
    while i < 32 {
        codes[i] = (i as u32 + 3, 0);
        i += 1;
    }
    while i < 53 {
        codes[i] = tail[i - 32];
        i += 1;
    }
    codes
};

/// State that carries from one block to the next within a frame.
pub(crate) struct FrameState {
    huffman: Option<HuffmanTable>,
    tables: [Option<FseTable>; 3],
    recent_offsets: [u64; 3],
}

impl FrameState {
    pub(crate) fn new() -> Self {
        Self { huffman: None, tables: [None, None, None], recent_offsets: [1, 4, 8] }
    }

    /// Resolves the table for one code according to its 2-bit mode.
    fn sequence_table(&mut self, code: Code, mode: u8, data: &[u8], from: usize) -> Result<(FseTable, usize), ZstdError> {
        let (table, used) = match mode {
            0 => (code.predefined(), 0),
            1 => (FseTable::single(byte_at(data, from)?), 1),
            2 => code.read_table(data, from)?,
            _ => {
                let kept = self.tables[code.index()].clone().ok_or(ZstdError::RepeatedTableMissing)?;
                return Ok((kept, 0));
            }
        };
        self.tables[code.index()] = Some(table.clone());
        Ok((table, used))
    }

    /// Picks the offset for a decoded offset code, updating the recent-offset history.
    fn resolve_offset(&mut self, code: u64, literal_length: usize) -> Result<u64, ZstdError> {
        let rep = &mut self.recent_offsets;
        if code > 3 {
            let offset = code - 3;
            *rep = [offset, rep[0], rep[1]];
            return Ok(offset);
        }
        let slot = if literal_length == 0 { code + 1 } else { code };
        match slot {
            1 => Ok(rep[0]),
            2 => {
                *rep = [rep[1], rep[0], rep[2]];
                Ok(rep[0])
            }
            3 => {
                *rep = [rep[2], rep[0], rep[1]];
                Ok(rep[0])
            }
            _ => {
                let offset = rep[0].saturating_sub(1);
                if offset < 1 {
                    return Err(ZstdError::BadRepeatOffset);
                }
                *rep = [offset, rep[0], rep[1]];
                Ok(offset)
            }
        }
    }
}

/// Decodes the compressed block `data[from..end]` and appends its output to `out`.
pub(crate) fn decode(
    data: &[u8],
    from: usize,
    end: usize,
    state: &mut FrameState,
    out: &mut Vec<u8>,
) -> Result<(), ZstdError> {
    let (literals, used) = literals::read(data, from, &mut state.huffman)?;
    let mut cursor = from + used;
    let first = byte_at(data, cursor)?;
    if first == 0 {
        out.extend_from_slice(&literals);
        return Ok(());
    }
    let count = if first < 128 {
        cursor += 1;
        usize::from(first)
    } else if first < 255 {
        let n = ((usize::from(first) - 128) << 8) + usize::from(byte_at(data, cursor + 1)?);
        cursor += 2;
        n
    } else {
        let n = usize::from(byte_at(data, cursor + 1)?)
            + (usize::from(byte_at(data, cursor + 2)?) << 8)
            + 0x7F00;
        cursor += 3;
        n
    };
    let modes = byte_at(data, cursor)?;
    cursor += 1;
    let (ll_table, used) = state.sequence_table(Code::LiteralLength, modes >> 6, data, cursor)?;
    cursor += used;
    let (of_table, used) = state.sequence_table(Code::Offset, (modes >> 4) & 3, data, cursor)?;
    cursor += used;
    let (ml_table, used) = state.sequence_table(Code::MatchLength, (modes >> 2) & 3, data, cursor)?;
    cursor += used;

    let mut bits = BackBits::new(data, cursor, end)?;
    let mut ll_state = bits.read(ll_table.log) as usize;
    let mut of_state = bits.read(of_table.log) as usize;
    let mut ml_state = bits.read(ml_table.log) as usize;
    let mut taken = 0usize;
    for k in 0..count {
        let ll = *ll_table.cells.get(ll_state).ok_or(ZstdError::BadSymbol)?;
        let of = *of_table.cells.get(of_state).ok_or(ZstdError::BadSymbol)?;
        let ml = *ml_table.cells.get(ml_state).ok_or(ZstdError::BadSymbol)?;
        // An offset code past 32 always ends in an offset before the start of the frame.
        if of.symbol > 32 {
            return Err(ZstdError::OffsetBeforeStart);
        }
        let offset_code = (1u64 << of.symbol) + bits.read(u32::from(of.symbol));
        let &(match_base, match_bits) =
            MATCH_LENGTH_CODES.get(usize::from(ml.symbol)).ok_or(ZstdError::BadSymbol)?;
        let match_len = match_base as usize + bits.read(match_bits) as usize;
        let &(lit_base, lit_bits) =
            LITERAL_LENGTH_CODES.get(usize::from(ll.symbol)).ok_or(ZstdError::BadSymbol)?;
        let lit_len = lit_base as usize + bits.read(lit_bits) as usize;
        let offset = state.resolve_offset(offset_code, lit_len)?;
        if k + 1 < count {
            ll_state = ll.base as usize + bits.read(u32::from(ll.bits)) as usize;
            ml_state = ml.base as usize + bits.read(u32::from(ml.bits)) as usize;
            of_state = of.base as usize + bits.read(u32::from(of.bits)) as usize;
        }
        // A literal run longer than what is left copies only what is left.
        let run = super::window(&literals, taken, lit_len);
        out.extend_from_slice(run);
        taken = taken.saturating_add(lit_len);
        let start = usize::try_from(offset)
            .ok()
            .and_then(|o| out.len().checked_sub(o))
            .ok_or(ZstdError::OffsetBeforeStart)?;
        if start + match_len <= out.len() {
            out.extend_from_within(start..start + match_len);
        } else {
            // Overlapping copy: the match repeats bytes it has just produced.
            for i in 0..match_len {
                out.push(out[start + i]);
            }
        }
    }
    if !bits.is_exhausted() {
        return Err(ZstdError::BadBitstream);
    }
    out.extend_from_slice(super::window(&literals, taken, usize::MAX));
    Ok(())
}
