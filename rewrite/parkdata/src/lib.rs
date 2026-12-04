#![forbid(unsafe_code)]
//! The user folder, live files, park profiles, companion plugins, the New Element Designs catalogue and
//! the download and naming half of the park reader.

pub mod entry;
pub mod companions;
pub mod error;
pub mod livefile;
pub mod localtime;
pub mod nedesigns;
pub mod ospath;
pub mod parkinfo;
pub mod process;
pub mod profiles;
pub mod pyjson;
pub mod pytext;
pub mod pyval;
pub mod root;
pub mod userdata;

pub use error::{Error, Result};
