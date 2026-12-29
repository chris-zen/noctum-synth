//! What a library holds at one moment, and how to find things in it.

use serde::{Deserialize, Serialize};

use crate::library::{LibraryPath, TrashEntry};

/// Most similar names a failed [`Snapshot::resolve`] suggests.
const SIMILAR_LIMIT: usize = 10;

/// Which patches a search looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    All,
    Factory,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    NotFound { similar: Vec<LibraryPath> },
    Ambiguous(Vec<LibraryPath>),
}

/// The folders and patches found by a scan, each in order.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    folders: Vec<LibraryPath>,
    patches: Vec<LibraryPath>,
    trash: Vec<TrashEntry>,
    factory_editable: bool,
}

impl Snapshot {
    pub(crate) fn new(mut folders: Vec<LibraryPath>, mut patches: Vec<LibraryPath>) -> Self {
        folders.sort();
        patches.sort();
        Self {
            folders,
            patches,
            trash: Vec::new(),
            factory_editable: false,
        }
    }

    pub(crate) fn with_trash(mut self, trash: Vec<TrashEntry>) -> Self {
        self.trash = trash;
        self
    }

    pub(crate) fn with_factory_editable(mut self, editable: bool) -> Self {
        self.factory_editable = editable;
        self
    }

    /// Whether `path` is factory content that may not be changed now.
    pub fn is_locked(&self, path: &LibraryPath) -> bool {
        !self.factory_editable && path.is_factory()
    }

    /// What can be restored, the latest first.
    pub fn trash(&self) -> &[TrashEntry] {
        &self.trash
    }

    /// Every folder but the root.
    pub fn folders(&self) -> &[LibraryPath] {
        &self.folders
    }

    pub fn patches(&self) -> &[LibraryPath] {
        &self.patches
    }

    /// The folders directly inside `folder`.
    pub fn subfolders<'a>(
        &'a self,
        folder: &'a LibraryPath,
    ) -> impl Iterator<Item = &'a LibraryPath> {
        self.folders
            .iter()
            .filter(move |path| path.parent() == *folder)
    }

    /// The patches directly inside `folder`.
    pub fn patches_in<'a>(
        &'a self,
        folder: &'a LibraryPath,
    ) -> impl Iterator<Item = &'a LibraryPath> {
        self.patches
            .iter()
            .filter(move |path| path.parent() == *folder)
    }

    /// Patches in `folder` and everything below it.
    pub fn patch_count(&self, folder: &LibraryPath) -> usize {
        self.patches
            .iter()
            .filter(|path| path.is_within(folder))
            .count()
    }

    /// The patches under `folder` whose path holds every word of `query`,
    /// ignoring case.
    pub fn search(&self, query: &str, folder: &LibraryPath, origin: Origin) -> Vec<&LibraryPath> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.patches
            .iter()
            .filter(|path| path.is_within(folder))
            .filter(|path| match origin {
                Origin::All => true,
                Origin::Factory => path.is_factory(),
                Origin::User => !path.is_factory(),
            })
            .filter(|path| {
                let text = path.as_str().to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .collect()
    }

    /// The patch meant by `name`: its full path, or its bare name when only one
    /// patch has it. An exact spelling wins over one differing in case.
    pub fn resolve(&self, name: &str) -> Result<&LibraryPath, ResolveError> {
        let wanted = name.trim();
        let folded = wanted.to_lowercase();
        let by_path = self
            .patches
            .iter()
            .find(|path| path.as_str() == wanted)
            .or_else(|| {
                self.patches
                    .iter()
                    .find(|path| path.as_str().to_lowercase() == folded)
            });
        if let Some(path) = by_path {
            return Ok(path);
        }
        let mut named: Vec<&LibraryPath> = self
            .patches
            .iter()
            .filter(|path| path.name() == wanted)
            .collect();
        if named.is_empty() {
            named = self
                .patches
                .iter()
                .filter(|path| path.name().to_lowercase() == folded)
                .collect();
        }
        match named.as_slice() {
            [only] => Ok(only),
            [] => Err(ResolveError::NotFound {
                similar: self
                    .patches
                    .iter()
                    .filter(|path| path.as_str().to_lowercase().contains(&folded))
                    .take(SIMILAR_LIMIT)
                    .cloned()
                    .collect(),
            }),
            _ => Err(ResolveError::Ambiguous(
                named.into_iter().cloned().collect(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::library::{
        LibraryPath,
        search::{Origin, ResolveError, Snapshot},
    };

    #[test]
    fn a_folder_lists_its_own_items_and_counts_all_below() {
        let library = sample();
        let bass = path("Bass");
        assert_eq!(names(library.subfolders(&bass)), ["Bass/Sub"]);
        assert_eq!(names(library.patches_in(&bass)), ["Bass/Deep"]);
        assert_eq!(library.patch_count(&bass), 2);
        assert_eq!(library.patch_count(&LibraryPath::root()), 4);
    }

    #[test]
    fn search_needs_every_word_in_the_name_or_folder() {
        let library = sample();
        let root = LibraryPath::root();
        let sub = path("Bass/Sub");
        let found =
            |query, folder, origin| names(library.search(query, folder, origin).into_iter());
        assert_eq!(
            found("DEEP bass", &root, Origin::All),
            ["Bass/Deep", "Bass/Sub/Deeper"]
        );
        assert_eq!(found("deep", &sub, Origin::All), ["Bass/Sub/Deeper"]);
        assert_eq!(found("", &root, Origin::Factory), ["Factory/Rev2/Pad"]);
        assert_eq!(found("", &root, Origin::User).len(), 3);
    }

    #[test]
    fn a_name_resolves_by_path_or_when_only_one_patch_has_it() {
        let library = sample();
        let resolve = |name| library.resolve(name).map(LibraryPath::as_str);
        assert_eq!(resolve("Bass/Deep"), Ok("Bass/Deep"));
        assert_eq!(resolve(" bass/sub/deeper "), Ok("Bass/Sub/Deeper"));
        assert_eq!(resolve("deeper"), Ok("Bass/Sub/Deeper"));
        assert_eq!(
            resolve("Pad"),
            Err(ResolveError::Ambiguous(vec![
                path("Factory/Rev2/Pad"),
                path("Seq/Pad"),
            ]))
        );
        assert_eq!(
            resolve("eep"),
            Err(ResolveError::NotFound {
                similar: vec![path("Bass/Deep"), path("Bass/Sub/Deeper")],
            })
        );
    }

    fn sample() -> Snapshot {
        Snapshot::new(
            ["Seq", "Bass/Sub", "Bass", "Factory", "Factory/Rev2"]
                .map(path)
                .to_vec(),
            [
                "Seq/Pad",
                "Bass/Sub/Deeper",
                "Bass/Deep",
                "Factory/Rev2/Pad",
            ]
            .map(path)
            .to_vec(),
        )
    }

    fn names<'a>(paths: impl Iterator<Item = &'a LibraryPath>) -> Vec<&'a str> {
        paths.map(LibraryPath::as_str).collect()
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
