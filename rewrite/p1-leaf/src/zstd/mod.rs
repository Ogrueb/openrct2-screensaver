//! A zstd decoder for frames without dictionaries (RFC 8878).

mod bits;
mod block;
mod error;
mod frame;
mod fse;
mod huffman;
mod literals;

pub use error::ZstdError;
pub use frame::decompress;

/// The bytes of `data` from `from`, at most `len` of them; empty when `from` is past the end.
pub(crate) fn window(data: &[u8], from: usize, len: usize) -> &[u8] {
    let start = from.min(data.len());
    let end = from.saturating_add(len).min(data.len());
    &data[start..end]
}

/// The byte at `at`, or a truncation error.
pub(crate) fn byte_at(data: &[u8], at: usize) -> Result<u8, ZstdError> {
    data.get(at).copied().ok_or(ZstdError::Truncated)
}

/// Little-endian value of the given bytes; a short slice reads only the bytes it has.
pub(crate) fn le_value(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |acc, &b| (acc << 8) | u64::from(b))
}
