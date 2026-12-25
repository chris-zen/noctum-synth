//! What the browser asks to be done to the library.

use crate::library::{ItemKind, LibraryPath};

/// A patch or a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub path: LibraryPath,
}

impl Item {
    pub fn patch(path: LibraryPath) -> Self {
        Self {
            kind: ItemKind::Patch,
            path,
        }
    }

    pub fn folder(path: LibraryPath) -> Self {
        Self {
            kind: ItemKind::Folder,
            path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Rename {
        item: Item,
        name: String,
    },
    /// Into the folder `to`, keeping their names.
    Move {
        items: Vec<Item>,
        to: LibraryPath,
    },
    /// Ask where to move them.
    ChooseDestination(Vec<Item>),
    /// Copy each beside itself.
    Duplicate(Vec<LibraryPath>),
    /// Ask where to copy them.
    ChooseCopy(Vec<LibraryPath>),
    /// A folder inside this one, to be named right away.
    NewFolder(LibraryPath),
    /// Ask, then move them to the trash.
    Trash(Vec<Item>),
    Restore(String),
    /// Show in the system's file manager.
    Reveal(Item),
}

/// What is being dragged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dragged(pub Vec<Item>);

impl Dragged {
    /// What follows the pointer.
    pub(crate) fn label(&self) -> String {
        match self.0.as_slice() {
            [item] => item.path.name().to_owned(),
            items => format!("{} patches", items.len()),
        }
    }
}
