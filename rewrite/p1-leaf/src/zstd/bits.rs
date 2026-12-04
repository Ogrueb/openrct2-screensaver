use super::ZstdError;

/// A bitstream consumed from its final marker bit towards its first bit.
pub(crate) struct BackBits<'a> {
    bytes: &'a [u8],
    pos: i64,
}

impl<'a> BackBits<'a> {
    /// The stream `data[start..end]`; its last byte must hold the marker bit.
    pub(crate) fn new(data: &'a [u8], start: usize, end: usize) -> Result<Self, ZstdError> {
        if end <= start {
            return Err(ZstdError::BadBitstream);
        }
        let last = *data.get(end - 1).ok_or(ZstdError::Truncated)?;
        if last == 0 {
            return Err(ZstdError::BadBitstream);
        }
        let bytes = &data[start..end];
        let marker = 7 - i64::from(last.leading_zeros());
        Ok(Self { bytes, pos: (bytes.len() as i64 - 1) * 8 + marker })
    }

    /// The next `n` bits (at most 56); bits before the start of the stream read as zero.
    pub(crate) fn read(&mut self, n: u32) -> u64 {
        let n = n.min(56);
        if n == 0 {
            return 0;
        }
        self.pos -= i64::from(n);
        let mask = (1u64 << n) - 1;
        if self.pos >= 0 {
            let lo = (self.pos >> 3) as usize;
            let chunk = super::le_value(super::window(self.bytes, lo, 8));
            return (chunk >> (self.pos & 7)) & mask;
        }
        let have = self.pos + i64::from(n);
        if have <= 0 {
            return 0;
        }
        let head = super::le_value(super::window(self.bytes, 0, 8));
        (head & ((1u64 << have) - 1)) << (-self.pos)
    }

    pub(crate) fn overflowed(&self) -> bool {
        self.pos < 0
    }

    pub(crate) fn is_exhausted(&self) -> bool {
        self.pos == 0
    }
}
