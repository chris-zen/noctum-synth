//! What can go wrong while loading or analysing audio.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The file could not be read or written.
    Io(String),
    /// A format or feature this crate does not handle.
    Unsupported(String),
    /// A request that cannot be satisfied, such as a time past the end.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) | Self::Unsupported(message) | Self::Invalid(message) => {
                formatter.write_str(message)
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}
