//! What can go wrong in a build: every variant is a place the generator stops with a message.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Something wrong with the playlist, a park or an option, in the words the tool prints.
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
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

macro_rules! from_stage {
    ($($t:ty),*) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Error::Value(e.to_string())
            }
        }
    )*};
}

from_stage!(
    parkdata::Error,
    parkread::park::ParkError,
    spots::SpotsError,
    viewgen::ViewError,
    routes::RouteError,
    serde_json::Error,
    textkit::Error
);
