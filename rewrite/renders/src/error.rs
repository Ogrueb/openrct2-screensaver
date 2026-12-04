//! Failures of the two tools; each one stands for a place where the Python raises or exits with a message.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// A value of the wrong kind or shape, or a message the tool prints.
    Value(String),
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn value(text: impl Into<String>) -> Error {
        Error::Value(text.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Value(text) => f.write_str(text),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::Value(e.to_string())
    }
}

impl From<parkdata::error::Error> for Error {
    fn from(e: parkdata::error::Error) -> Error {
        Error::Value(e.to_string())
    }
}

impl From<parkread::park::ParkError> for Error {
    fn from(e: parkread::park::ParkError) -> Error {
        Error::Value(e.to_string())
    }
}

impl From<pipeline::Error> for Error {
    fn from(e: pipeline::Error) -> Error {
        match e {
            pipeline::Error::Io(e) => Error::Io(e),
            other => Error::Value(other.to_string()),
        }
    }
}

impl From<routes::RouteError> for Error {
    fn from(e: routes::RouteError) -> Error {
        Error::Value(e.to_string())
    }
}
