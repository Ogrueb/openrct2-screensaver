//! The generator's command line and the tasks the game starts: installing into the game's user folder, the
//! editor's edits and properties pulled from the game's storage, generator registration, the live tasks and the
//! gallery's details; plus the `bakelive` tool.
#![forbid(unsafe_code)]

pub mod entry;
pub mod bakelive;
pub mod clock;
pub mod cli;
pub mod edits;
pub mod error;
pub mod fsutil;
pub mod gallery;
pub mod install;
pub mod live;
pub mod parks;
pub mod playlists;
pub mod registry;
pub mod store;
pub mod task;
pub mod transfer;

pub use error::{Error, Result};
