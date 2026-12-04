use super::error::{ParkError, Result};

/// A read position in a body buffer. Positions may run past the end; only typed reads fail there.
#[derive(Clone)]
pub struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

#[derive(Clone, Copy)]
pub struct ArrayHeader {
    pub count: u32,
    pub element_size: u32,
}

fn clamp(n: u64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

impl<'a> Cursor<'a> {
    pub fn at(data: &'a [u8], pos: u64) -> Self {
        Cursor { data, pos: clamp(pos) }
    }

    /// Up to `n` bytes; a short (even empty) slice when the data runs out, as slicing does.
    pub fn take(&mut self, n: u64) -> &'a [u8] {
        let start = self.pos.min(self.data.len());
        let end = start.saturating_add(clamp(n)).min(self.data.len());
        self.pos = self.pos.saturating_add(clamp(n));
        &self.data[start..end]
    }

    pub fn skip(&mut self, n: u64) {
        self.pos = self.pos.saturating_add(clamp(n));
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    /// Everything from the current position on (empty when past the end).
    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or_default()
    }

    pub fn jump_to(&mut self, pos: usize) {
        self.pos = pos;
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N as u64).try_into().map_err(|_| ParkError::Truncated)
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.fixed().map(u32::from_le_bytes)
    }

    pub fn i32(&mut self) -> Result<i32> {
        self.fixed().map(i32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64> {
        self.fixed().map(u64::from_le_bytes)
    }

    pub fn i64(&mut self) -> Result<i64> {
        self.fixed().map(i64::from_le_bytes)
    }

    /// A NUL-terminated string; bytes that are not UTF-8 become U+FFFD.
    pub fn string(&mut self) -> Result<String> {
        let rest = self.data.get(self.pos..).ok_or(ParkError::UnterminatedString)?;
        let len = rest.iter().position(|&b| b == 0).ok_or(ParkError::UnterminatedString)?;
        self.pos += len + 1;
        Ok(String::from_utf8_lossy(&rest[..len]).into_owned())
    }

    pub fn array_header(&mut self) -> Result<ArrayHeader> {
        Ok(ArrayHeader { count: self.u32()?, element_size: self.u32()? })
    }

    /// Steps over an array: by the declared element size when it has one, else by `fallback`
    /// bytes for each element.
    pub fn skip_array(&mut self, fallback: u64) -> Result<()> {
        let header = self.array_header()?;
        let each = if header.element_size != 0 { header.element_size.into() } else { fallback };
        self.skip(u64::from(header.count) * each);
        Ok(())
    }
}
