//! Text tools: a TOML writer that can also patch a document in place, and the camera-log reader.
#![forbid(unsafe_code)]

pub mod entry;
pub mod cameralog;
pub mod pytext;
pub mod tomlwrite;

/// Everything that can go wrong in these tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A value TOML cannot hold (null) or data of the wrong shape.
    Data(String),
    /// A file or document that cannot be read.
    Input(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Data(m) | Error::Input(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}
