//! What any instrument does with its patches: the library and which of them is
//! loaded ([`store`]), and the [`history`] of the live one. An instrument says
//! what its patches are with [`PatchFormat`].

pub mod history;
pub mod store;
#[cfg(test)]
mod test_patches;

use serde::{Serialize, de::DeserializeOwned};

/// How an instrument's patches are written, read, compared and named.
///
/// Implement it on a type of your own, which is only ever named as a type
/// parameter: the patch itself usually belongs to another crate.
pub trait PatchFormat {
    /// The sound as the app holds it.
    type Patch: Clone;
    /// The patch as JSON holds it: in a library file, and within the history
    /// and the autosave.
    type File: Serialize + DeserializeOwned;

    /// Of a patch file in the library, without the dot.
    const EXTENSION: &'static str;
    /// The version of the format that the autosave is marked with. One marked
    /// newer is not read.
    const SCHEMA_VERSION: u8;

    fn to_file(patch: &Self::Patch) -> Self::File;

    /// `None` for a file this build cannot play, such as one from a newer
    /// version.
    fn from_file(file: Self::File) -> Option<Self::Patch>;

    /// The patch in the text of a patch file, or why there is none.
    fn parse(text: &str) -> Result<Self::Patch, String> {
        let file = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Self::from_file(file)
            .ok_or_else(|| "this version of the app does not support it".to_owned())
    }

    /// Whether both would write the same file, so that neither counts as a
    /// modification of the other.
    fn same(a: &Self::Patch, b: &Self::Patch) -> bool {
        let json = |patch| serde_json::to_string(&Self::to_file(patch)).ok();
        json(a) == json(b)
    }

    /// The name the patch carries in itself, or empty if it has none. It names a
    /// patch that is not in the library yet, and one that replaced another in
    /// the history.
    fn title(patch: &Self::Patch) -> &str;

    /// How the history names a changed value, given its place in
    /// [`Self::File`] as a path such as `filter.cutoff` or `rows[2].on`.
    fn value_name(path: &str) -> String;
}
