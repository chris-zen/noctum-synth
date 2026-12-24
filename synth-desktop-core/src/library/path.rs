//! Where folders and patches are inside a library.

use std::{cmp::Ordering, fmt, path::PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::library::LibraryError;

/// The top folder that holds the factory patches.
pub const FACTORY_FOLDER: &str = "Factory";

const SEPARATOR: char = '/';
const MAX_NAME_BYTES: usize = 120;
/// Characters some system refuses in a file name.
const FORBIDDEN: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// A folder or a patch under the library's `patches/` folder: names joined by
/// `/`, without the file extension. Empty is the library itself. It cannot
/// point outside the library.
///
/// Parsing accepts any name already found on disk; [`check_name`] is the
/// stricter rule for names being created.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct LibraryPath(String);

impl LibraryPath {
    pub fn root() -> Self {
        Self::default()
    }

    pub fn parse(text: &str) -> Result<Self, LibraryError> {
        if text.is_empty() {
            return Ok(Self::root());
        }
        if text.split(SEPARATOR).all(is_safe) {
            Ok(Self(text.to_owned()))
        } else {
            Err(LibraryError::InvalidName(text.to_owned()))
        }
    }

    /// The item called `name` inside this folder.
    pub fn join(&self, name: &str) -> Result<Self, LibraryError> {
        if !is_safe(name) || name.contains(SEPARATOR) {
            return Err(LibraryError::InvalidName(name.to_owned()));
        }
        Ok(if self.is_root() {
            Self(name.to_owned())
        } else {
            Self(format!("{}{SEPARATOR}{name}", self.0))
        })
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last name; empty for the root.
    pub fn name(&self) -> &str {
        self.0.rsplit(SEPARATOR).next().unwrap_or_default()
    }

    /// The folder this is in; the root is its own parent.
    pub fn parent(&self) -> Self {
        match self.0.rsplit_once(SEPARATOR) {
            Some((parent, _)) => Self(parent.to_owned()),
            None => Self::root(),
        }
    }

    /// The names from the top down.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split(SEPARATOR).filter(|name| !name.is_empty())
    }

    /// Whether this is `folder` or something inside it.
    pub fn is_within(&self, folder: &Self) -> bool {
        folder.is_root()
            || self
                .0
                .strip_prefix(&folder.0)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(SEPARATOR))
    }

    /// This path after `from`, which it is within, became `to`.
    pub fn rebased(&self, from: &Self, to: &Self) -> Option<Self> {
        if from.is_root() || !self.is_within(from) {
            return None;
        }
        Some(Self(format!("{}{}", to.0, &self.0[from.0.len()..])))
    }

    pub fn is_factory(&self) -> bool {
        self.segments()
            .next()
            .is_some_and(|top| top.eq_ignore_ascii_case(FACTORY_FOLDER))
    }

    pub(crate) fn to_relative(&self) -> PathBuf {
        self.segments().collect()
    }
}

/// Folder by folder, ignoring case.
impl Ord for LibraryPath {
    fn cmp(&self, other: &Self) -> Ordering {
        let folded = |path: &Self| path.segments().map(str::to_lowercase).collect::<Vec<_>>();
        folded(self)
            .cmp(&folded(other))
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for LibraryPath {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for LibraryPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for LibraryPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for LibraryPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(de::Error::custom)
    }
}

/// Whether `name` may be given to a new folder or patch. It must work as a
/// file name on macOS, Linux and Windows.
pub fn check_name(name: &str) -> Result<(), LibraryError> {
    let fits = is_safe(name)
        && name.len() <= MAX_NAME_BYTES
        && name.trim() == name
        && !name.ends_with('.')
        && !name
            .chars()
            .any(|character| character.is_control() || FORBIDDEN.contains(&character));
    if fits {
        Ok(())
    } else {
        Err(LibraryError::InvalidName(name.to_owned()))
    }
}

/// Whether `name` stays inside its folder. Hidden names are left alone.
fn is_safe(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('\0')
        // On Windows these start another path: `\x` or `C:`.
        && !(cfg!(windows) && name.contains(['\\', ':']))
}

#[cfg(test)]
mod tests {
    use crate::library::path::{LibraryPath, check_name};

    #[test]
    fn paths_cannot_leave_the_library() {
        for text in ["..", "a/../b", "/etc", "a//b", "a/", ".hidden", "a/.hidden"] {
            assert!(LibraryPath::parse(text).is_err(), "{text}");
        }
        assert!(LibraryPath::root().join("a/b").is_err());
        assert!(LibraryPath::parse("").unwrap().is_root());
    }

    #[test]
    fn a_path_knows_its_name_parent_and_contents() {
        let patch = path("Bass/Sub/Deep 2");
        assert_eq!(patch.name(), "Deep 2");
        assert_eq!(patch.parent(), path("Bass/Sub"));
        assert_eq!(path("Bass").parent(), LibraryPath::root());
        assert!(patch.is_within(&path("Bass")));
        assert!(patch.is_within(&LibraryPath::root()));
        assert!(!path("Bassline").is_within(&path("Bass")));
        assert_eq!(
            patch.rebased(&path("Bass"), &path("Low/End")),
            Some(path("Low/End/Sub/Deep 2"))
        );
        assert_eq!(patch.rebased(&path("Seq"), &path("Low")), None);
    }

    #[test]
    fn factory_is_the_top_folder_in_any_case() {
        assert!(path("factory/Prophet-Rev2").is_factory());
        assert!(path("Factory").is_factory());
        assert!(!path("Mine/Factory").is_factory());
    }

    #[test]
    fn order_is_folder_by_folder_ignoring_case() {
        let mut paths = [path("b"), path("A b"), path("A/z"), path("a/B")];
        paths.sort();
        assert_eq!(paths.map(|p| p.to_string()), ["a/B", "A/z", "A b", "b"]);
    }

    #[test]
    fn new_names_work_as_file_names_everywhere() {
        for name in ["Deep Bass 2", "F1-001-Pad", "Ünison (soft)", "v2.5"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        let long = "x".repeat(121);
        for name in ["", " a", "a ", "a.", ".a", "a/b", "a:b", "a?", "a\n", &long] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
