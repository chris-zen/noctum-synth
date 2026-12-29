//! What `library.json` knows about patches beyond their files.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::library::{ItemKind, LibraryPath};

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LibraryIndex {
    /// Patches an AI wrote.
    pub ai_made: BTreeSet<LibraryPath>,
    /// Factory patches that were written once, and are not written again.
    pub installed: BTreeSet<LibraryPath>,
}

impl LibraryIndex {
    /// The marked patches that the item at `path` is or holds.
    pub fn within(&self, kind: ItemKind, path: &LibraryPath) -> BTreeSet<LibraryPath> {
        self.ai_made
            .iter()
            .filter(|marked| match kind {
                ItemKind::Patch => *marked == path,
                // A patch may share its name with the folder, and is not in it.
                ItemKind::Folder => *marked != path && marked.is_within(path),
            })
            .cloned()
            .collect()
    }

    /// Carries the marks of a moved item to its new path.
    pub fn relocate(&mut self, kind: ItemKind, from: &LibraryPath, to: &LibraryPath) {
        for marked in self.within(kind, from) {
            if let Some(moved) = marked.rebased(from, to) {
                self.ai_made.remove(&marked);
                self.ai_made.insert(moved);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::library::{ItemKind, LibraryPath, index::LibraryIndex};

    #[test]
    fn a_folder_and_a_patch_of_one_name_keep_their_own_marks() {
        let mut index = LibraryIndex {
            ai_made: ["Bass", "Bass/Deep", "Bassline"].map(path).into(),
            ..LibraryIndex::default()
        };

        index.relocate(ItemKind::Folder, &path("Bass"), &path("Low"));
        assert_eq!(
            index.ai_made,
            ["Bass", "Bassline", "Low/Deep"].map(path).into()
        );

        index.relocate(ItemKind::Patch, &path("Bass"), &path("Sub"));
        assert_eq!(
            index.ai_made,
            ["Bassline", "Low/Deep", "Sub"].map(path).into()
        );
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
