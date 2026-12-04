use super::{le_value, window, ZstdError};

/// One state of a decoding table.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cell {
    pub symbol: u8,
    pub bits: u8,
    pub base: u32,
}

/// A finite-state-entropy decoding table.
#[derive(Debug, Clone)]
pub(crate) struct FseTable {
    pub log: u32,
    pub cells: Vec<Cell>,
}

/// Which of the three sequence codes a table belongs to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Code {
    LiteralLength,
    Offset,
    MatchLength,
}

impl Code {
    pub(crate) fn index(self) -> usize {
        self as usize
    }

    fn limits(self) -> (u32, usize) {
        match self {
            Self::LiteralLength => (9, 35),
            Self::Offset => (8, 31),
            Self::MatchLength => (9, 52),
        }
    }

    pub(crate) fn predefined(self) -> FseTable {
        let (counts, log): (&[i16], u32) = match self {
            Self::LiteralLength => (&LL_DEFAULT, 6),
            Self::Offset => (&OF_DEFAULT, 5),
            Self::MatchLength => (&ML_DEFAULT, 6),
        };
        FseTable::build(counts, log)
    }

    /// A table described in the stream at `data[from..]`, and the bytes it took.
    pub(crate) fn read_table(self, data: &[u8], from: usize) -> Result<(FseTable, usize), ZstdError> {
        let (max_log, max_symbol) = self.limits();
        FseTable::read(data, from, max_log, max_symbol)
    }
}

const LL_DEFAULT: [i16; 36] = [
    4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1, -1, -1, -1,
    -1,
];
const OF_DEFAULT: [i16; 29] =
    [1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1];
const ML_DEFAULT: [i16; 53] = {
    let mut counts = [1i16; 53];
    let head = [1, 4, 3, 2, 2, 2, 2, 2, 2];
    let mut i = 0;
    while i < head.len() {
        counts[i] = head[i];
        i += 1;
    }
    let mut j = 46;
    while j < 53 {
        counts[j] = -1;
        j += 1;
    }
    counts
};

impl FseTable {
    /// Reads a table description at `data[from..]`; also returns the bytes it took.
    pub(crate) fn read(
        data: &[u8],
        from: usize,
        max_log: u32,
        max_symbol: usize,
    ) -> Result<(Self, usize), ZstdError> {
        let (counts, log, used) = read_counts(window(data, from, 512), max_log, max_symbol)?;
        Ok((Self::build(&counts, log), used))
    }

    /// A table with a single state that always yields `symbol` and reads no bits.
    pub(crate) fn single(symbol: u8) -> Self {
        Self { log: 0, cells: vec![Cell { symbol, bits: 0, base: 0 }] }
    }

    /// The decoding table for normalised `counts` (-1 marks a less-than-one probability).
    pub(crate) fn build(counts: &[i16], log: u32) -> Self {
        let size = 1usize << log;
        let mut symbols = vec![0u8; size];
        let mut next_state: Vec<u32> = Vec::with_capacity(counts.len());
        let mut high = size as isize - 1;
        for (s, &c) in counts.iter().enumerate() {
            if c == -1 {
                if let Some(slot) = usize::try_from(high).ok().and_then(|h| symbols.get_mut(h)) {
                    *slot = s as u8;
                }
                high -= 1;
                next_state.push(1);
            } else {
                next_state.push(c.max(0) as u32);
            }
        }
        let step = (size >> 1) + (size >> 3) + 3;
        let mask = size - 1;
        let mut pos = 0usize;
        for (s, &c) in counts.iter().enumerate() {
            for _ in 0..c.max(0) {
                symbols[pos] = s as u8;
                pos = (pos + step) & mask;
                while pos as isize > high {
                    pos = (pos + step) & mask;
                }
            }
        }
        let cells = symbols
            .iter()
            .map(|&s| {
                let state = &mut next_state[usize::from(s)];
                let nxt = *state;
                *state += 1;
                let bits = log - (31 - nxt.max(1).leading_zeros());
                Cell { symbol: s, bits: bits as u8, base: (nxt << bits).wrapping_sub(size as u32) }
            })
            .collect();
        Self { log, cells }
    }
}

/// Reads the table description at the start of `bytes`: counts, accuracy log, bytes used.
fn read_counts(bytes: &[u8], max_log: u32, max_symbol: usize) -> Result<(Vec<i16>, u32, usize), ZstdError> {
    // Bits past the end of the (at most 512-byte) window read as zero.
    let peek = |pos: usize, n: u32| -> u32 {
        let chunk = le_value(window(bytes, pos / 8, 8));
        ((chunk >> (pos % 8)) & ((1u64 << n) - 1)) as u32
    };
    let log = (peek(0, 4)) + 5;
    if log > max_log {
        return Err(ZstdError::BadFseTable);
    }
    let mut pos = 4usize;
    let mut remaining = (1i32 << log) + 1;
    let mut threshold = 1i32 << log;
    let mut nbits = log + 1;
    let mut counts: Vec<i16> = Vec::new();
    let mut after_zero = false;
    while remaining > 1 && counts.len() <= max_symbol {
        if after_zero {
            let mut zeros = counts.len();
            while peek(pos, 16) == 0xFFFF {
                zeros += 24;
                pos += 16;
            }
            while peek(pos, 2) == 3 {
                zeros += 3;
                pos += 2;
            }
            zeros += peek(pos, 2) as usize;
            pos += 2;
            counts.resize(zeros.max(counts.len()), 0);
            if counts.len() > max_symbol {
                break;
            }
        }
        let biggest = 2 * threshold - 1 - remaining;
        let mut v = peek(pos, nbits - 1) as i32;
        if v < biggest {
            pos += nbits as usize - 1;
        } else {
            v = peek(pos, nbits) as i32;
            if v >= threshold {
                v -= biggest;
            }
            pos += nbits as usize;
        }
        v -= 1;
        remaining -= v.abs();
        counts.push(v as i16);
        after_zero = v == 0;
        while remaining < threshold {
            nbits -= 1;
            threshold >>= 1;
        }
    }
    if remaining != 1 || counts.len() > max_symbol + 1 {
        return Err(ZstdError::BadFseTable);
    }
    Ok((counts, log, (pos + 7) >> 3))
}
