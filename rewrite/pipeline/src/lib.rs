//! The generator's build: a playlist resolved park by park into views, the title sequence written, the park
//! cache, the editor's edits and per-park settings, and the two tools that drive the generator directly
//! (`ridesurvey`, `viewstability`).
//!
//! The entry points a later worker builds on: [`build::build`] (a playlist into a sequence folder, giving a
//! [`build::Built`]), [`park::resolve_park`] (one park into a [`park::Park`]), [`assets::Assets`] (what the Python
//! keeps as module state: the New Element Designs catalogue and the profiles' spots and shows).
#![forbid(unsafe_code)]

pub mod entry;
pub mod assets;
pub mod build;
pub mod build_cli;
pub mod bounds;
pub mod cli;
pub mod cache;
pub mod defaults;
pub mod edits;
pub mod error;
pub mod gallery;
pub mod park;
pub mod playlist;
pub mod props;
pub mod resolve;
pub mod script;
pub mod settings;
pub mod stability;
pub mod survey;
pub mod text;

pub use defaults::{Layout, Table};
pub use error::{Error, Result};
