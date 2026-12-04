use std::fmt;

/// Why a task stopped; the text is what the tools print and what the game's result files carry.
#[derive(Debug)]
pub enum Error {
    /// A refused request or a document of the wrong shape.
    Value(String),
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn value(text: impl Into<String>) -> Error {
        Error::Value(text.into())
    }

    /// The message a result file carries (never empty).
    pub fn message(&self) -> String {
        let text = self.to_string();
        if text.is_empty() {
            "Error".to_owned()
        } else {
            text
        }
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

impl From<pipeline::Error> for Error {
    fn from(e: pipeline::Error) -> Self {
        match e {
            pipeline::Error::Io(e) => Error::Io(e),
            pipeline::Error::Value(text) => Error::Value(text),
        }
    }
}

impl From<imports::Error> for Error {
    fn from(e: imports::Error) -> Self {
        match e {
            imports::Error::Io(e) => Error::Io(e),
            other => Error::Value(other.to_string()),
        }
    }
}

impl From<parkdata::Error> for Error {
    fn from(e: parkdata::Error) -> Self {
        match e {
            parkdata::Error::Io(e) => Error::Io(e),
            other => Error::Value(other.to_string()),
        }
    }
}

macro_rules! from_text {
    ($($t:ty),*) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Error::Value(e.to_string())
            }
        }
    )*};
}

from_text!(
    parkread::park::ParkError,
    serde_json::Error,
    textkit::Error,
    viewgen::ViewError,
    spots::SpotsError
);
