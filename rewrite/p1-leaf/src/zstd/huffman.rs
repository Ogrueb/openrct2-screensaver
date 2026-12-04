use super::bits::BackBits;
use super::fse::FseTable;
use super::{byte_at, window, ZstdError};

const MAX_TABLE_BITS: u32 = 24;
const MAX_WEIGHTS: usize = 256;

/// A prefix-code table indexed by the next `max_bits` bits of the stream.
#[derive(Debug, Clone)]
pub(crate) struct HuffmanTable {
    max_bits: u32,
    symbols: Vec<u8>,
    lengths: Vec<u8>,
}

impl HuffmanTable {
    /// Reads the tree description at `data[from..]`; also returns the bytes it took.
    pub(crate) fn read(data: &[u8], from: usize) -> Result<(Self, usize), ZstdError> {
        let head = usize::from(byte_at(data, from)?);
        let (mut weights, used) = if head < 128 {
            (Self::fse_weights(data, from, head)?, 1 + head)
        } else {
            let count = head - 127;
            let weights = (0..count)
                .map(|i| {
                    let b = byte_at(data, from + 1 + i / 2)?;
                    Ok(if i % 2 == 0 { b >> 4 } else { b & 15 })
                })
                .collect::<Result<Vec<u8>, ZstdError>>()?;
            (weights, 1 + count.div_ceil(2))
        };
        if weights.iter().any(|&w| w as u32 > MAX_TABLE_BITS) {
            return Err(ZstdError::TooLarge);
        }
        let total: u64 = weights.iter().filter(|&&w| w != 0).map(|&w| 1u64 << (w - 1)).sum();
        let max_bits = u64::BITS - total.leading_zeros();
        if max_bits > MAX_TABLE_BITS {
            return Err(ZstdError::TooLarge);
        }
        let rest = (1u64 << max_bits) - total;
        if rest & (rest - 1) != 0 {
            return Err(ZstdError::BadHuffmanWeights);
        }
        weights.push((u64::BITS - rest.leading_zeros()) as u8);
        let heaviest = weights.iter().copied().max().unwrap_or(0);
        let mut symbols = Vec::with_capacity(1 << max_bits);
        let mut lengths = Vec::with_capacity(1 << max_bits);
        for w in 1..=heaviest {
            for (s, _) in weights.iter().enumerate().filter(|(_, &sw)| sw == w) {
                let symbol = u8::try_from(s).map_err(|_| ZstdError::BadSymbol)?;
                let run = 1usize << (w - 1);
                symbols.resize(symbols.len() + run, symbol);
                lengths.resize(lengths.len() + run, (max_bits + 1 - u32::from(w)) as u8);
            }
        }
        Ok((Self { max_bits, symbols, lengths }, used))
    }

    /// Weights stored as an FSE-coded stream of `head` bytes after the header byte.
    fn fse_weights(data: &[u8], from: usize, head: usize) -> Result<Vec<u8>, ZstdError> {
        let (table, table_len) = FseTable::read(data, from + 1, 6, 255)?;
        let mut bits = BackBits::new(data, from + 1 + table_len, from + 1 + head)?;
        let mut a = bits.read(table.log) as usize;
        let mut b = bits.read(table.log) as usize;
        let mut weights = Vec::new();
        // Decoding alternates between two states until the stream runs dry.
        loop {
            let cell = *table.cells.get(a).ok_or(ZstdError::BadSymbol)?;
            weights.push(cell.symbol);
            a = cell.base as usize + bits.read(u32::from(cell.bits)) as usize;
            if bits.overflowed() {
                weights.push(table.cells.get(b).ok_or(ZstdError::BadSymbol)?.symbol);
                break;
            }
            let cell = *table.cells.get(b).ok_or(ZstdError::BadSymbol)?;
            weights.push(cell.symbol);
            b = cell.base as usize + bits.read(u32::from(cell.bits)) as usize;
            if bits.overflowed() {
                weights.push(table.cells.get(a).ok_or(ZstdError::BadSymbol)?.symbol);
                break;
            }
            // Guard for a stream that never ends (the reference would loop without end here).
            if weights.len() > MAX_WEIGHTS {
                return Err(ZstdError::TooLarge);
            }
        }
        Ok(weights)
    }

    /// Decodes `count` literals from the stream `data[start..end]` onto `out`.
    pub(crate) fn decode_stream(
        &self,
        data: &[u8],
        start: usize,
        end: usize,
        count: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), ZstdError> {
        if end <= start {
            return Err(ZstdError::BadHuffmanStream);
        }
        let last = *data.get(end - 1).ok_or(ZstdError::Truncated)?;
        if last == 0 {
            return Err(ZstdError::BadHuffmanStream);
        }
        let mut cursor = end - 1;
        let mut have = 7 - last.leading_zeros();
        let mut acc = u128::from(last) & ((1u128 << have) - 1);
        let max_bits = self.max_bits;
        let mask = (1u128 << max_bits) - 1;
        for _ in 0..count {
            if have < max_bits {
                let take = 7.min(cursor - start);
                if take > 0 {
                    let fresh = window(data, cursor - take, take)
                        .iter()
                        .rev()
                        .fold(0u128, |acc, &b| (acc << 8) | u128::from(b));
                    acc = (acc << (8 * take)) | fresh;
                    cursor -= take;
                    have += 8 * take as u32;
                }
                if have < max_bits {
                    acc <<= max_bits - have;
                    have = max_bits;
                }
            }
            let i = ((acc >> (have - max_bits)) & mask) as usize;
            let (&symbol, &length) = self.symbols.get(i).zip(self.lengths.get(i)).ok_or(ZstdError::BadSymbol)?;
            out.push(symbol);
            have -= u32::from(length);
            acc &= (1u128 << have) - 1;
        }
        Ok(())
    }
}
