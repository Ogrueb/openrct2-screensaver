//! The view generator's routes and pans: ride pans, the circuit order, nudges, beads, pan timing and the
//! event views placed on the route.
#![forbid(unsafe_code)]

pub mod circuit;
pub mod error;
pub mod events;
pub mod geometry;
mod num;
pub mod opts;
pub mod pans;
pub mod parkscene;
pub mod placement;
pub mod rides;
pub mod track;
pub mod view;

pub use error::{Result, RouteError};
pub use opts::Opts;
pub use view::View;
