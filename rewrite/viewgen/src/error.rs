use std::fmt;

/// Why a stage of the view generator could not finish.
#[derive(Debug)]
pub enum ViewError {
    Spots(spots::SpotsError),
    /// A file or archive that could not be read.
    Input(String),
    /// An option is absent or unusable.
    BadOption(&'static str),
    /// The input makes a step undefined (an empty set, a zero divisor, a missing entry).
    Degenerate(&'static str),
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ViewError::Spots(e) => write!(f, "{e}"),
            ViewError::Input(what) => write!(f, "{what}"),
            ViewError::BadOption(name) => write!(f, "option {name} is missing or unusable"),
            ViewError::Degenerate(what) => write!(f, "degenerate input: {what}"),
        }
    }
}

impl std::error::Error for ViewError {}

impl From<spots::SpotsError> for ViewError {
    fn from(e: spots::SpotsError) -> Self {
        ViewError::Spots(e)
    }
}

pub type Result<T> = std::result::Result<T, ViewError>;
