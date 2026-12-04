use std::fmt;

/// Why an import or a bundle operation failed; each variant is a place where the tools raise.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// A value of the wrong kind or shape, or a refused request.
    Value(String),
    Data(parkdata::Error),
    Park(parkread::park::ParkError),
    Zip(String),
    Json(String),
    Toml(String),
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
            Error::Value(s) | Error::Zip(s) | Error::Json(s) | Error::Toml(s) => write!(f, "{s}"),
            Error::Data(e) => write!(f, "{e}"),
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

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Error::Zip(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e.to_string())
    }
}

impl From<textkit::Error> for Error {
    fn from(e: textkit::Error) -> Self {
        Error::Toml(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
