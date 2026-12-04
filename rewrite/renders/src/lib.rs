//! The view-drawing tools: `renderviews` (a contact sheet of a built playlist's views) and `drawviews` (a local
//! page where views are drawn as boxes on renders of each park).
#![forbid(unsafe_code)]

pub mod entry;
pub mod contact;
pub mod draw;
pub mod drawn;
pub mod error;
pub mod geometry;
pub mod plan;
pub mod playlist;
pub mod renders;
pub mod render_cli;
pub mod screen;
pub mod server;
pub mod sheet;
pub mod state;
pub mod store;
pub mod text;

pub use error::{Error, Result};
