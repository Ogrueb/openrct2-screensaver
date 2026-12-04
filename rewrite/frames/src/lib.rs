//! The caption frames and textures: mouldings, mat, velvets and the Aero and Canvas pieces as PNG files.
#![forbid(unsafe_code)]

pub mod entry;
pub mod mt;
pub mod moulding;
pub mod noise;
pub mod num;
pub mod pieces;
pub mod png;
pub mod render;
pub mod tool;

use std::path::PathBuf;

/// What can go wrong while drawing.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// An option the port cannot carry out.
    Unsupported(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Unsupported(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// The repository root: `RCT_SCREENSAVER_ROOT`, else the first folder above the running executable holding
/// `tools/data/nedesigns.json`.
pub fn project_root() -> Option<PathBuf> {
    if let Some(r) = std::env::var_os("RCT_SCREENSAVER_ROOT") {
        return Some(PathBuf::from(r));
    }
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().skip(1).find(|d| d.join("tools/data/nedesigns.json").is_file()).map(PathBuf::from)
}
