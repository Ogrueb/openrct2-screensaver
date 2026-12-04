//! What can go wrong in a route stage: the places the Python raises.

use std::fmt;

#[derive(Debug)]
pub enum RouteError {
    /// A view or option lacks a member the stage reads.
    Missing(&'static str),
    /// A value the stage cannot use (wrong type, an empty set, a zero divisor).
    Value(String),
    /// The park data under a stage could not be read.
    Park(String),
}

pub type Result<T> = std::result::Result<T, RouteError>;

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RouteError::Missing(what) => write!(f, "missing {what}"),
            RouteError::Value(what) => write!(f, "{what}"),
            RouteError::Park(what) => write!(f, "park: {what}"),
        }
    }
}

impl std::error::Error for RouteError {}

impl RouteError {
    pub fn value(what: impl Into<String>) -> RouteError {
        RouteError::Value(what.into())
    }
}

impl From<spots::SpotsError> for RouteError {
    fn from(e: spots::SpotsError) -> Self {
        RouteError::Park(e.to_string())
    }
}

impl From<parkread::park::ParkError> for RouteError {
    fn from(e: parkread::park::ParkError) -> Self {
        RouteError::Park(e.to_string())
    }
}

impl From<parkdata::Error> for RouteError {
    fn from(e: parkdata::Error) -> Self {
        RouteError::Value(e.to_string())
    }
}
