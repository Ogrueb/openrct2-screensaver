//! Icon drawing for the screensaver mode's controls bar and the main menu's button.
#![forbid(unsafe_code)]

pub mod entry;
pub mod cli;
pub mod menu;
pub mod png;
pub mod render;
pub mod root;
pub mod shapes;

use std::fmt;

/// Why an operation failed.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Msg(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Msg(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub(crate) fn msg<T>(m: &str) -> Result<T, Error> {
    Err(Error::Msg(m.to_string()))
}

/// Rounds half to even, as Python's `round` does.
pub fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && r % 2.0 != 0.0 {
        r - x.signum()
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_half_to_even() {
        assert_eq!(round_half_even(42.5), 42.0);
        assert_eq!(round_half_even(59.5), 60.0);
        assert_eq!(round_half_even(-0.5), 0.0);
        assert_eq!(round_half_even(2.6), 3.0);
    }

    #[test]
    fn sizes_are_sorted_and_unique() {
        let s = render::sizes();
        assert_eq!(s.first(), Some(&20));
        assert!(s.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn menu_icon_header_ends_with_newline() {
        let spans = [menu::Span { y: 0, x: 0, length: 3, index: 12 }];
        assert!(menu::header(&spans).unwrap().ends_with("\n"));
        assert!(menu::trim(&[]).is_err());
    }
}
