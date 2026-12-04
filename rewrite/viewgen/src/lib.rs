//! The view generator's later stages: hold times, district and tower views, the grid method, and the points of
//! interest and watershed districts of `tools/districts.py`.
#![forbid(unsafe_code)]

pub mod entry;
pub mod cli;
pub mod district_views;
pub mod draw;
pub mod error;
pub mod json;
pub mod generate;
pub mod grid;
pub mod holds;
pub mod options;
pub mod points;
pub mod pyround;
mod pyset;
pub mod screen;
pub mod source;
pub mod tower_views;
pub mod view;
pub mod watershed;

pub use error::{Result, ViewError};
pub use options::ViewOptions;
