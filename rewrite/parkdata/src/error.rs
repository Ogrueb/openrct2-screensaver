use std::fmt;

/// Why an operation of this crate failed; every variant is a place where the Python raises.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// A value of the wrong kind or shape (Python's `ValueError`, `TypeError`, `KeyError`).
    Value(String),
    Park(parkread::park::ParkError),
    Zip(String),
    Toml(String),
    Json(String),
}

impl Error {
    pub fn value(text: impl Into<String>) -> Self {
        Error::Value(text.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Value(s) | Error::Zip(s) | Error::Toml(s) | Error::Json(s) => write!(f, "{s}"),
            Error::Park(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<parkread::park::ParkError> for Error {
    fn from(e: parkread::park::ParkError) -> Self {
        Error::Park(e)
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Error::Zip(e.to_string())
    }
}

impl From<toml::de::Error> for Error {
    fn from(e: toml::de::Error) -> Self {
        Error::Toml(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
