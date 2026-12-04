use std::fmt;

use parkread::park::ParkError;

/// Why the scoring stage could not answer for a park.
#[derive(Debug)]
pub enum SpotsError {
    Park(ParkError),
    /// A chunk the requested options need is not in the file.
    MissingChunk(u32),
    /// An option is absent or has a value the stage cannot read.
    BadOption(&'static str),
    /// The park's shape makes an arithmetic step undefined (an empty set, a zero divisor, a tile off the grid).
    Degenerate(&'static str),
}

impl fmt::Display for SpotsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpotsError::Park(e) => write!(f, "park: {e}"),
            SpotsError::MissingChunk(id) => write!(f, "chunk {id:#x} is missing"),
            SpotsError::BadOption(name) => write!(f, "option {name} is missing or unusable"),
            SpotsError::Degenerate(what) => write!(f, "degenerate park: {what}"),
        }
    }
}

impl std::error::Error for SpotsError {}

impl From<ParkError> for SpotsError {
    fn from(e: ParkError) -> Self {
        SpotsError::Park(e)
    }
}

pub type Result<T> = std::result::Result<T, SpotsError>;
