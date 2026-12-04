use std::fmt;

/// Why a performance tool gave up.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Json(serde_json::Error),
    Data(parkdata::Error),
    Park(parkread::park::ParkError),
    /// A value or file that is not what the tool reads, or a refusal worded for the user.
    Value(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn value(text: impl Into<String>) -> Self {
        Error::Value(text.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Json(e) => write!(f, "{e}"),
            Error::Data(e) => write!(f, "{e}"),
            Error::Park(e) => write!(f, "{e}"),
            Error::Value(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

impl From<parkdata::Error> for Error {
    fn from(e: parkdata::Error) -> Self {
        Error::Data(e)
    }
}

impl From<parkread::park::ParkError> for Error {
    fn from(e: parkread::park::ParkError) -> Self {
        Error::Park(e)
    }
}

impl From<toml::de::Error> for Error {
    fn from(e: toml::de::Error) -> Self {
        Error::Value(e.to_string())
    }
}
