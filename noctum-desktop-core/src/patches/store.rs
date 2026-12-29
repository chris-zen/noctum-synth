//! An instrument's patch library, and which of its patches is loaded.
//!
//! [`PatchStore`] does not hold the live patch: the caller does, and passes it
//! in to be saved or compared. Beside the library it keeps the autosave,
//! `patch.json`: the live patch with the name it was loaded under.
//!
//! Paths in the library are [`LibraryPath`]s. After changing
//! [`PatchStore::library`] directly, call [`PatchStore::refresh`].

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{
    library::{
        FACTORY_FOLDER, ItemKind, LibraryError, LibraryPath, LibraryStore, ResolveError, Snapshot,
        ui::{Change, Item},
    },
    patches::PatchFormat,
};

const AUTOSAVE_FILE: &str = "patch.json";

pub struct PatchStore<F: PatchFormat> {
    /// The files, for moving and trashing them and for the marks of the AI's.
    pub library: LibraryStore,
    /// Why the last load, save, send, import or change to the library failed,
    /// for the patch bar to show. The next try or load replaces it.
    pub last_error: Option<String>,
    loaded: LoadedPatch<F::Patch>,
    /// The library as of the last [`Self::refresh`].
    snapshot: Arc<Snapshot>,
    /// The list the loaded patch was picked from, for stepping to the next.
    browse_list: Vec<LibraryPath>,
    config_dir: PathBuf,
}

impl<F: PatchFormat> PatchStore<F> {
    /// The library in the app folder `config_dir`. `migrate` brings one from an
    /// older layout up to date before it is read; it is not called without a
    /// folder.
    pub fn open(config_dir: &Path, migrate: impl FnOnce(&Path, &mut LibraryStore)) -> Self {
        let mut library = LibraryStore::open(config_dir, F::EXTENSION);
        if !config_dir.as_os_str().is_empty() {
            migrate(config_dir, &mut library);
        }
        let snapshot = Arc::new(library.scan());
        Self {
            library,
            last_error: None,
            loaded: LoadedPatch {
                name: String::new(),
                baseline: None,
            },
            snapshot,
            browse_list: Vec::new(),
            config_dir: config_dir.to_path_buf(),
        }
    }

    /// Lets the factory patches be changed like the user's own, or locks them.
    pub fn set_factory_editable(&mut self, editable: bool) {
        let top = LibraryPath::parse(FACTORY_FOLDER).expect("it is a name");
        if self.snapshot.is_locked(&top) == editable {
            self.library.set_factory_editable(editable);
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        self.snapshot = Arc::new(self.library.scan());
    }

    /// Cheap to clone, so a list can be drawn while patches are loaded.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.clone()
    }

    /// Library path of the loaded patch; empty for none.
    pub fn loaded_name(&self) -> &str {
        &self.loaded.name
    }

    pub fn loaded_path(&self) -> Option<LibraryPath> {
        LibraryPath::parse(&self.loaded.name)
            .ok()
            .filter(|path| !path.is_root())
    }

    /// Which patch is loaded, to come back to with
    /// [`Self::restore_loaded_state`].
    pub(crate) fn loaded_state(&self) -> LoadedPatch<F::Patch> {
        self.loaded.clone()
    }

    pub(crate) fn restore_loaded_state(&mut self, loaded: LoadedPatch<F::Patch>) {
        self.loaded = loaded;
    }

    /// Takes back what [`Self::load_autosave`] gave beside the patch.
    pub fn restore_autosave_metadata(&mut self, loaded_name: &str, baseline: Option<F::Patch>) {
        // Autosaves from before folders name a patch without its path.
        let found = self.snapshot.resolve(loaded_name).ok();
        self.loaded.name = found.map(LibraryPath::to_string).unwrap_or_default();
        // A mix of two patches has no name, but was modified.
        let known = !self.loaded.name.is_empty() || loaded_name.is_empty();
        self.loaded.baseline = baseline.filter(|_| known);
    }

    /// Puts back the name that went with a patch from the history. The
    /// baseline is what the file holds now, so the modified mark stays true.
    pub(crate) fn restore_loaded_name(&mut self, name: &str, patch: &F::Patch) {
        let found = self.snapshot.resolve(name).ok().map(LibraryPath::to_string);
        match found.and_then(|path| Some((self.load_patch(&path).ok()?, path))) {
            Some((stored, path)) => {
                self.set_loaded_patch(&path, &stored);
            }
            None => self.set_loaded_patch("", patch),
        }
    }

    /// Notes that `patch` is now loaded from `path`, or from nowhere if that is
    /// empty.
    pub fn set_loaded_patch(&mut self, path: &str, patch: &F::Patch) {
        self.loaded.name = path.to_string();
        self.last_error = None;
        self.loaded.baseline = (!path.is_empty()).then(|| patch.clone());
    }

    /// Notes that part of `before` was replaced by part of another patch. The
    /// mix is unsaved, so that Save asks for a name, and counts as modified.
    pub fn set_mixed(&mut self, before: F::Patch) {
        self.loaded.name.clear();
        self.last_error = None;
        self.loaded.baseline.get_or_insert(before);
    }

    /// Where the user's own saves go by default: beside the loaded patch, or
    /// the top of the library.
    pub fn save_folder(&self) -> LibraryPath {
        self.loaded_path()
            .filter(|path| !self.library.is_locked(path))
            .map_or_else(LibraryPath::root, |path| path.parent())
    }

    /// The loaded patch, if Save may write over it: not a locked factory one.
    pub fn save_in_place(&self) -> Option<LibraryPath> {
        self.loaded_path()
            .filter(|path| !self.library.is_locked(path))
    }

    pub fn is_modified(&self, current: &F::Patch) -> bool {
        self.loaded
            .baseline
            .as_ref()
            .is_some_and(|baseline| !F::same(baseline, current))
    }

    /// The patch of that path, however its case is written.
    pub fn existing(&self, path: &LibraryPath) -> Option<&LibraryPath> {
        self.snapshot
            .patches()
            .iter()
            .find(|found| found.as_str().eq_ignore_ascii_case(path.as_str()))
    }

    /// The patch meant by `name`, a path or an unambiguous bare name.
    pub fn resolve(&self, name: &str) -> Result<LibraryPath, ResolveError> {
        self.snapshot.resolve(name).cloned()
    }

    /// The patch in the file of `path`, or why it cannot be read.
    pub fn load_patch(&self, path: &str) -> Result<F::Patch, String> {
        let read = || {
            let path = LibraryPath::parse(path).map_err(|error| error.to_string())?;
            let contents = self
                .library
                .read(&path)
                .map_err(|error| error.to_string())?;
            F::parse(&contents)
        };
        read().map_err(|reason| format!("Patch {path:?} could not be read: {reason}"))
    }

    /// Writes `patch` to the library and leaves the loaded patch as it is.
    pub fn write_patch(
        &mut self,
        path: &LibraryPath,
        patch: &F::Patch,
    ) -> Result<LibraryPath, LibraryError> {
        let written = self.library.write(path, &patch_json::<F>(patch)?)?;
        self.refresh();
        Ok(written)
    }

    /// Writes `patch` as `path`, which becomes the loaded patch.
    pub fn save(
        &mut self,
        path: &LibraryPath,
        patch: &F::Patch,
    ) -> Result<LibraryPath, LibraryError> {
        let written = self.write_patch(path, patch)?;
        self.set_loaded_patch(written.as_str(), patch);
        Ok(written)
    }

    /// [`Self::save`] from Save As. Replacing another patch makes it the
    /// user's, whoever made it.
    pub fn save_as(
        &mut self,
        path: &LibraryPath,
        patch: &F::Patch,
    ) -> Result<LibraryPath, LibraryError> {
        let another = path.as_str() != self.loaded.name;
        let written = self.save(path, patch)?;
        if another {
            self.library.unmark_ai_made(&written);
        }
        Ok(written)
    }

    pub fn create_folder(&mut self, folder: &LibraryPath) -> Result<LibraryPath, LibraryError> {
        let created = self.library.create_folder(folder)?;
        self.refresh();
        Ok(created)
    }

    /// Stores a received patch. A factory one is replaced; elsewhere a patch of
    /// the same name is kept and the new one numbered. Call [`Self::refresh`]
    /// after the last one.
    pub fn import(
        &mut self,
        path: &LibraryPath,
        patch: &F::Patch,
    ) -> Result<LibraryPath, LibraryError> {
        let json = patch_json::<F>(patch)?;
        if path.is_factory() {
            return match self.library.write_factory(path, &json) {
                Err(LibraryError::AlreadyExists(spelled)) => {
                    self.library.write_factory(&spelled, &json)
                }
                written => written,
            };
        }
        let mut target = path.clone();
        for number in 2.. {
            if !self.library.exists(ItemKind::Patch, &target) {
                break;
            }
            if self.library.read(&target)? == json {
                return Ok(target);
            }
            target = path.parent().join(&format!("{}_{number}", path.name()))?;
        }
        self.library.write(&target, &json)
    }

    pub fn save_autosave(&self, patch: &F::Patch) {
        let file = AutosaveFile {
            schema_version: F::SCHEMA_VERSION,
            patch: F::to_file(patch),
            loaded_name: self.loaded.name.clone(),
            baseline: self.loaded.baseline.as_ref().map(F::to_file),
            // Read by builds from before the name field became a button.
            save_name: self
                .loaded_path()
                .map(|path| path.name().to_owned())
                .unwrap_or_default(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&file) {
            let _ = std::fs::write(self.config_dir.join(AUTOSAVE_FILE), json);
        }
    }

    /// The autosaved patch, the name it was loaded under, and what it was then.
    pub fn load_autosave(&self) -> Option<(F::Patch, String, Option<F::Patch>)> {
        let contents = std::fs::read_to_string(self.config_dir.join(AUTOSAVE_FILE)).ok()?;
        let file = serde_json::from_str::<AutosaveFile<F::File>>(&contents).ok()?;
        if file.schema_version > F::SCHEMA_VERSION {
            return None;
        }
        Some((
            F::from_file(file.patch)?,
            file.loaded_name,
            file.baseline.and_then(F::from_file),
        ))
    }

    /// Remembers that an AI wrote this patch.
    pub fn mark_ai_created(&mut self, path: &LibraryPath) {
        self.library.mark_ai_made(path);
    }

    /// Keeps up with a patch or folder that was moved or trashed.
    pub fn follow(&mut self, change: &Change) {
        self.browse_list = std::mem::take(&mut self.browse_list)
            .into_iter()
            .filter_map(|path| change.follow(&Item::patch(path)))
            .collect();
        self.loaded.follow(change);
    }

    pub(crate) fn set_browse_list(&mut self, list: Vec<LibraryPath>) {
        self.browse_list = list;
    }

    /// The patch `delta` steps from the loaded one in the list it was picked
    /// from, else in its folder, or in the whole library when none is loaded.
    pub(crate) fn adjacent_patch_name(&self, delta: isize) -> Option<String> {
        let loaded = self.loaded_path();
        let listed = loaded
            .as_ref()
            .is_some_and(|path| self.browse_list.contains(path));
        let names: Vec<&LibraryPath> = match &loaded {
            _ if listed => self.browse_list.iter().collect(),
            Some(path) => {
                let folder = path.parent();
                self.snapshot
                    .patches()
                    .iter()
                    .filter(|found| found.parent() == folder)
                    .collect()
            }
            None => self.snapshot.patches().iter().collect(),
        };
        if names.is_empty() {
            return None;
        }
        let index = names
            .iter()
            .position(|path| path.as_str() == self.loaded.name)
            .unwrap_or(0);
        let next = (index as isize + delta).rem_euclid(names.len() as isize) as usize;
        Some(names[next].to_string())
    }
}

/// Which patch of the library is loaded, and what it was then.
#[derive(Clone)]
pub(crate) struct LoadedPatch<P> {
    /// Its library path; empty for none.
    name: String,
    baseline: Option<P>,
}

impl<P> LoadedPatch<P> {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Keeps up with a patch or folder that was moved or trashed.
    pub(crate) fn follow(&mut self, change: &Change) {
        let Ok(path) = LibraryPath::parse(&self.name) else {
            return;
        };
        if path.is_root() {
            return;
        }
        match change.follow(&Item::patch(path)) {
            Some(path) => self.name = path.to_string(),
            // The patch stays, as an unsaved one.
            None => {
                self.name.clear();
                self.baseline = None;
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>")
)]
struct AutosaveFile<T> {
    schema_version: u8,
    patch: T,
    #[serde(default)]
    loaded_name: String,
    #[serde(default)]
    baseline: Option<T>,
    #[serde(default)]
    save_name: String,
}

fn patch_json<F: PatchFormat>(patch: &F::Patch) -> Result<String, LibraryError> {
    serde_json::to_string_pretty(&F::to_file(patch))
        .map_err(|error| LibraryError::Io(std::io::Error::other(error)))
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::{
        library::{
            LibraryPath,
            ui::{Change, Item},
        },
        patches::{
            store::PatchStore,
            test_patches::{TestPatch, TestPatches},
        },
    };

    #[test]
    fn the_loaded_patch_follows_a_move_and_is_unsaved_once_trashed() {
        let (root, mut store) = empty();
        let patch = TestPatch::default();
        store.write_patch(&path("Ideas/Pad"), &patch).unwrap();
        store.set_loaded_patch("Ideas/Pad", &patch);
        store.set_browse_list(vec![path("Ideas/Pad"), path("Keys")]);

        let folder = Item::folder(path("Ideas"));
        store.follow(&Change::Moved {
            item: folder.clone(),
            to: path("Kept"),
        });
        assert_eq!(store.loaded_name(), "Kept/Pad");

        store.follow(&Change::Trashed(Item::folder(path("Kept"))));
        assert_eq!(store.loaded_name(), "");
        assert!(store.loaded.baseline.is_none());

        store.mark_ai_created(&path("Ideas/Pad"));
        // The marks are kept in a file, so they survive a restart.
        assert!(open(&root).library.is_ai_made(&path("Ideas/Pad")));
    }

    #[test]
    fn adjacent_patch_navigation_stays_in_the_folder_and_wraps() {
        let (_root, mut store) = empty();
        let patch = TestPatch::default();
        for name in ["Bass/a", "Bass/b", "Bass/c", "Seq/d"] {
            store.write_patch(&path(name), &patch).unwrap();
        }
        store.set_loaded_patch("Bass/a", &patch);
        assert_eq!(store.adjacent_patch_name(-1).as_deref(), Some("Bass/c"));
        assert_eq!(store.adjacent_patch_name(1).as_deref(), Some("Bass/b"));
    }

    #[test]
    fn save_writes_over_the_users_own_patches_only() {
        let (_root, mut store) = empty();
        let patch = TestPatch::default();
        assert_eq!(store.save_in_place(), None);
        store.set_loaded_patch("Factory/Bank 1/Pad", &patch);
        assert_eq!(store.save_in_place(), None);
        assert!(store.save_folder().is_root());
        store.set_loaded_patch("Bass/Deep", &patch);
        assert_eq!(store.save_in_place(), Some(path("Bass/Deep")));
        assert_eq!(store.save_folder(), path("Bass"));
    }

    #[test]
    fn replacing_an_ai_patch_by_hand_makes_it_the_users() {
        let (_root, mut store) = empty();
        let patch = TestPatch::default();
        store.write_patch(&path("Idea"), &patch).unwrap();
        store.mark_ai_created(&path("Idea"));
        store.set_loaded_patch("Other", &patch);
        store.save_as(&path("Idea"), &patch).unwrap();
        assert!(!store.library.is_ai_made(&path("Idea")));
    }

    #[test]
    fn stepping_follows_the_list_the_patch_was_picked_from() {
        let (_root, mut store) = empty();
        let patch = TestPatch::default();
        store.set_browse_list(["Bass/a", "Seq/d"].map(path).to_vec());
        store.set_loaded_patch("Seq/d", &patch);
        assert_eq!(store.adjacent_patch_name(1).as_deref(), Some("Bass/a"));
    }

    #[test]
    fn imports_replace_factory_slots_and_number_the_rest() {
        let (_root, mut store) = empty();
        let mut patch = TestPatch::default();
        let slot = path("Factory/Bank 1/Pad");
        store.import(&slot, &patch).unwrap();
        let loose = path("Imports/Pad");
        assert_eq!(store.import(&loose, &patch).unwrap(), loose);
        assert_eq!(store.import(&loose, &patch).unwrap(), loose);

        patch.cutoff = 48.0;
        assert_eq!(store.import(&slot, &patch).unwrap(), slot);
        assert_eq!(store.import(&loose, &patch).unwrap(), path("Imports/Pad_2"));
        assert_eq!(store.load_patch(slot.as_str()).unwrap().cutoff, 48.0);
    }

    #[test]
    fn the_autosave_keeps_the_patch_its_name_and_the_modified_mark() {
        let (root, mut store) = empty();
        let saved = TestPatch::default();
        store.save(&path("Mine/Pad"), &saved).unwrap();
        let edited = TestPatch {
            cutoff: 300.0,
            ..TestPatch::default()
        };
        assert!(!store.is_modified(&saved));
        assert!(store.is_modified(&edited));
        store.save_autosave(&edited);

        let mut again = open(&root);
        let (patch, name, baseline) = again.load_autosave().unwrap();
        again.restore_autosave_metadata(&name, baseline);
        assert_eq!(patch.cutoff, 300.0);
        assert_eq!(again.loaded_name(), "Mine/Pad");
        assert!(again.is_modified(&patch));
        assert!(!again.is_modified(&saved));
    }

    #[test]
    fn a_patch_that_cannot_be_read_says_why() {
        let (_root, mut store) = empty();
        let broken = path("Mine/broken");
        store.library.write(&broken, "{").unwrap();
        let error = store.load_patch(broken.as_str()).err().unwrap();
        assert!(error.contains("Mine/broken"), "{error}");
    }

    #[test]
    fn names_from_before_folders_find_their_patch() {
        let (_root, mut store) = empty();
        let patch = TestPatch::default();
        let factory = path("Factory/Bank 2/F2-007-Pad");
        store.import(&factory, &patch).unwrap();
        store.refresh();

        store.restore_autosave_metadata("F2-007-Pad", Some(patch.clone()));
        assert_eq!(store.loaded_name(), factory.as_str());
        store.restore_loaded_name("F2-007-Pad", &patch);
        assert_eq!(store.loaded_name(), factory.as_str());
        store.restore_loaded_name("gone", &patch);
        assert_eq!(store.loaded_name(), "");
    }

    fn empty() -> (TempDir, PatchStore<TestPatches>) {
        let root = tempfile::tempdir().unwrap();
        let store = open(&root);
        (root, store)
    }

    fn open(root: &TempDir) -> PatchStore<TestPatches> {
        PatchStore::open(root.path(), |_, _| {})
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
