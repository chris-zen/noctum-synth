//! Chimera's use of the patch library: the files, and which one is loaded.

use std::{path::Path, sync::Arc};

use synth_chimera::{FACTORY_PATCHES, Patch, PatchFile};
use synth_desktop_core::library::{
    FACTORY_FOLDER, ItemKind, LibraryError, LibraryPath, LibraryStore, Snapshot,
    ui::{Change, Item},
};

/// Extension of a patch file: a [`PatchFile`] as JSON.
pub const EXTENSION: &str = "chimera";

pub struct Patches {
    pub library: LibraryStore,
    /// The library as of the last [`Self::refresh`].
    snapshot: Arc<Snapshot>,
    loaded: Option<LibraryPath>,
    /// What the loaded patch's file holds.
    baseline: Option<Patch>,
}

impl Patches {
    /// The library in the app's folder `dir`.
    pub fn open(dir: &Path) -> Self {
        let library = LibraryStore::open(dir, EXTENSION);
        let snapshot = Arc::new(library.scan());
        Self {
            library,
            snapshot,
            loaded: None,
            baseline: None,
        }
    }

    /// Puts each factory patch that is not there into the factory folder. A
    /// file that is there stays as it is, so that no patch is ever written
    /// over; removing one brings the current version back at the next start.
    pub fn install_factory(&mut self) -> Result<(), LibraryError> {
        for factory in &FACTORY_PATCHES {
            let path = LibraryPath::parse(&format!("{FACTORY_FOLDER}/{}", factory.path))?;
            if !self.library.exists(ItemKind::Patch, &path) {
                self.library
                    .write_factory(&path, &to_json(&factory.patch)?)?;
            }
        }
        self.refresh();
        Ok(())
    }

    pub fn refresh(&mut self) {
        self.snapshot = Arc::new(self.library.scan());
    }

    /// Cheap to clone, so a list can be drawn while patches are loaded.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.clone()
    }

    pub fn loaded(&self) -> Option<&LibraryPath> {
        self.loaded.as_ref()
    }

    /// Whether `current` differs from the file of the loaded patch.
    pub fn is_modified(&self, current: &Patch) -> bool {
        self.baseline.is_some_and(|baseline| baseline != *current)
    }

    /// The patch a file holds, without loading it.
    pub fn read(&self, path: &LibraryPath) -> Result<Patch, String> {
        let text = self.library.read(path).map_err(|error| error.to_string())?;
        let file: PatchFile = serde_json::from_str(&text)
            .map_err(|error| format!("\"{path}\" is not a Chimera patch: {error}"))?;
        file.into_patch()
            .ok_or_else(|| format!("\"{path}\" was made by a newer version"))
    }

    pub fn load(&mut self, path: &LibraryPath) -> Result<Patch, String> {
        let patch = self.read(path)?;
        self.loaded = Some(path.clone());
        self.baseline = Some(patch);
        Ok(patch)
    }

    /// The patch of that name, if just one has it, or of that full path.
    pub fn resolve(&self, name: &str) -> Result<LibraryPath, String> {
        self.snapshot
            .resolve(name)
            .cloned()
            .map_err(|error| format!("Cannot find patch {name:?}: {error:?}"))
    }

    /// The patch of that path, however its case is written.
    pub fn existing(&self, path: &LibraryPath) -> Option<&LibraryPath> {
        self.snapshot
            .patches()
            .iter()
            .find(|found| found.as_str().eq_ignore_ascii_case(path.as_str()))
    }

    /// Writes `patch` as `path`, which becomes the loaded patch.
    pub fn save(&mut self, path: &LibraryPath, patch: &Patch) -> Result<LibraryPath, LibraryError> {
        let written = self.library.write(path, &to_json(patch)?)?;
        self.refresh();
        self.loaded = Some(written.clone());
        self.baseline = Some(*patch);
        Ok(written)
    }

    pub fn create_folder(&mut self, folder: &LibraryPath) -> Result<LibraryPath, LibraryError> {
        let created = self.library.create_folder(folder)?;
        self.refresh();
        Ok(created)
    }

    /// Which patch is loaded, and what its file holds, to come back to.
    pub fn loaded_state(&self) -> (Option<LibraryPath>, Option<Patch>) {
        (self.loaded.clone(), self.baseline)
    }

    pub fn restore_state(&mut self, (loaded, baseline): (Option<LibraryPath>, Option<Patch>)) {
        self.loaded = loaded;
        self.baseline = baseline;
    }

    /// Takes up the patch loaded when the app last ran, keeping the sound.
    pub fn reopen(&mut self, name: &str) {
        if let Ok(path) = self.resolve(name) {
            // The load only marks the patch; the sound is the one last left.
            let _ = self.load(&path);
        }
    }

    /// Keeps up with a moved or trashed item.
    pub fn follow(&mut self, change: &Change) {
        if let Some(path) = self.loaded.take() {
            self.loaded = change.follow(&Item::patch(path));
            if self.loaded.is_none() {
                self.baseline = None;
            }
        }
    }

    /// Whether a file of that path exists.
    pub fn exists(&self, path: &LibraryPath) -> bool {
        self.library.exists(ItemKind::Patch, path)
    }
}

/// What a file of the patch holds.
fn to_json(patch: &Patch) -> Result<String, LibraryError> {
    Ok(serde_json::to_string_pretty(&PatchFile::from(patch)).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use synth_chimera::{ExciterEngine, ParamId, ResonatorEngine};

    use super::*;

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }

    #[test]
    fn a_patch_round_trips_through_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        let mut patch = Patch::default();
        for (index, id) in ParamId::ALL.into_iter().enumerate() {
            patch.set_param(id, index as f32 * 0.09);
        }

        patches.save(&path("Bass/Deep"), &patch).unwrap();
        assert!(dir.path().join("patches/Bass/Deep.chimera").is_file());
        assert!(!patches.is_modified(&patch));
        assert!(patches.is_modified(&Patch::default()));

        let mut reopened = Patches::open(dir.path());
        let found = reopened.resolve("deep").unwrap();
        assert_eq!(reopened.load(&found), Ok(patch));
        assert_eq!(reopened.loaded(), Some(&path("Bass/Deep")));
    }

    #[test]
    fn an_old_file_with_a_missing_field_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        std::fs::write(
            dir.path().join("patches/Old.chimera"),
            r#"{"schema_version": 1, "resonator": {"engine": "modal"}}"#,
        )
        .unwrap();
        patches.refresh();

        let loaded = patches.load(&path("Old")).unwrap();

        assert_eq!(loaded.resonator.engine, ResonatorEngine::Modal);
        assert_eq!(loaded.resonator.damping, Patch::default().resonator.damping);
        assert_eq!(loaded.exciter, Patch::default().exciter);
    }

    /// The files hold an engine by its name.
    #[test]
    fn a_patch_of_each_exciter_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        for engine in ExciterEngine::ALL {
            let mut patch = Patch::default();
            patch.exciter.engine = engine;
            patches.save(&path(engine.name()), &patch).unwrap();
            assert_eq!(patches.load(&path(engine.name())), Ok(patch));
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_leaves_the_loaded_patch() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        patches.save(&path("Good"), &Patch::default()).unwrap();
        std::fs::write(dir.path().join("patches/Bad.chimera"), "{").unwrap();
        patches.refresh();

        assert!(patches.load(&path("Bad")).is_err());
        assert_eq!(patches.loaded(), Some(&path("Good")));
    }

    #[test]
    fn the_factory_patches_load_from_a_read_only_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        patches.install_factory().unwrap();

        assert_eq!(patches.snapshot().patches().len(), FACTORY_PATCHES.len());
        for factory in &FACTORY_PATCHES {
            let found = path(&format!("Factory/{}", factory.path));
            assert_eq!(patches.load(&found), Ok(factory.patch), "{found}");
            assert!(matches!(
                patches.save(&found, &Patch::default()),
                Err(LibraryError::ReadOnly(_))
            ));
        }
    }

    #[test]
    fn installing_again_writes_over_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut patches = Patches::open(dir.path());
        let mine = Patch {
            resonator: synth_chimera::ResonatorPatch {
                damping: 0.9,
                ..Default::default()
            },
            ..Patch::default()
        };
        // The user's own, under the name of a factory one.
        patches.save(&path("Bass/Round Bass"), &mine).unwrap();
        patches.install_factory().unwrap();
        // A factory file changed by hand, and one removed.
        let changed = dir.path().join("patches/Factory/Bass/Round Bass.chimera");
        std::fs::write(&changed, "changed").unwrap();
        let removed = dir.path().join("patches/Factory/Mallet/Marimba.chimera");
        std::fs::remove_file(&removed).unwrap();

        patches.install_factory().unwrap();

        assert_eq!(patches.load(&path("Bass/Round Bass")), Ok(mine));
        assert_eq!(std::fs::read_to_string(&changed).unwrap(), "changed");
        assert!(removed.is_file());
    }
}
