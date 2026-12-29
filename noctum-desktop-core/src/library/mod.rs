//! The patch library: patches kept as files in folders, for any instrument.
//!
//! An instrument's folder holds `patches/`, the tree the user sees; `trash/`,
//! where removed items go; and `library.json`, what is known about patches
//! beyond their files. The library only moves text about: what a patch file
//! holds is the instrument's business.
//!
//! The top folder [`FACTORY_FOLDER`] is read-only, except through
//! [`LibraryStore::write_factory`] and after
//! [`LibraryStore::set_factory_editable`].

mod index;
mod path;
mod search;
mod store;
pub mod ui;

use std::{error::Error, fmt};

pub use crate::library::{
    path::{FACTORY_FOLDER, LibraryPath, check_name},
    search::{Origin, ResolveError, Snapshot},
    store::{ItemKind, LibraryStore, TrashEntry},
};

#[derive(Debug)]
pub enum LibraryError {
    /// The text cannot be used as the name of a folder or patch.
    InvalidName(String),
    /// Factory content cannot be changed.
    ReadOnly(LibraryPath),
    AlreadyExists(LibraryPath),
    NotFound(LibraryPath),
    /// A folder cannot be moved inside itself.
    IntoItself(LibraryPath),
    Io(std::io::Error),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(name) => write!(f, "{name:?} cannot be used as a name"),
            Self::ReadOnly(path) => write!(f, "\"{path}\" is factory content and is read-only"),
            Self::AlreadyExists(path) => write!(f, "\"{path}\" already exists"),
            Self::NotFound(path) => write!(f, "there is no \"{path}\""),
            Self::IntoItself(path) => write!(f, "\"{path}\" cannot be moved inside itself"),
            Self::Io(error) => write!(f, "file operation failed: {error}"),
        }
    }
}

impl Error for LibraryError {}

impl From<std::io::Error> for LibraryError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
