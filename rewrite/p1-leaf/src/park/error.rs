use std::fmt;

use crate::zstd::ZstdError;

/// Why a park file (or one of its chunks) was rejected.
#[derive(Debug)]
pub enum ParkError {
    /// A fixed-size field or table lay past the end of the data.
    Truncated,
    /// A string had no terminating NUL.
    UnterminatedString,
    NotAPark,
    Gzip(&'static str),
    Zstd(ZstdError),
    UnknownDescriptorKind(u32),
    UnknownEntityType(u32),
    /// A water level that does not fit the byte array it is stored in.
    WaterLevelRange(u8),
}

impl fmt::Display for ParkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParkError::Truncated => write!(f, "data ends inside a field"),
            ParkError::UnterminatedString => write!(f, "string without terminator"),
            ParkError::NotAPark => write!(f, "not a .park file"),
            ParkError::Gzip(why) => write!(f, "gzip: {why}"),
            ParkError::Zstd(e) => write!(f, "zstd: {e:?}"),
            ParkError::UnknownDescriptorKind(k) => write!(f, "unknown descriptor kind {k}"),
            ParkError::UnknownEntityType(t) => write!(f, "unknown entity type {t}"),
            ParkError::WaterLevelRange(v) => write!(f, "water level {v} doubles past a byte"),
        }
    }
}

impl std::error::Error for ParkError {}

impl From<ZstdError> for ParkError {
    fn from(e: ZstdError) -> Self {
        ParkError::Zstd(e)
    }
}

pub type Result<T> = std::result::Result<T, ParkError>;
