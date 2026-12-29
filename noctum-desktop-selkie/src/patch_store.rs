//! Where Selkie's patches come from: its library with the factory patches.

use std::path::Path;

use noctum_desktop_core::library::{FACTORY_FOLDER, LibraryError, LibraryPath, LibraryStore};
use noctum_selkie::{
    FACTORY_PATCHES, Multi,
    preset::json::{self, File},
};

use crate::patch_format::PatchStore;

/// The library in Selkie's folder `dir`, with the factory patches.
pub fn open(dir: &Path) -> PatchStore {
    PatchStore::open(dir, |_, library| {
        if let Err(error) = install_factory(library) {
            eprintln!("Could not install the factory patches: {error}");
        }
    })
}

/// Puts each factory patch that the library has not had yet into the factory folder.
/// The files are the user's from then on: none is written again, so changing, renaming
/// or removing one sticks.
fn install_factory(library: &mut LibraryStore) -> Result<(), LibraryError> {
    for factory in &FACTORY_PATCHES {
        let path = LibraryPath::parse(&format!("{FACTORY_FOLDER}/{}", factory.path))?;
        let file = json::to_file(&Multi::from(factory.program()), "");
        library.install_factory(&path, &to_json(&file)?)?;
    }
    Ok(())
}

fn to_json(file: &File) -> Result<String, LibraryError> {
    Ok(serde_json::to_string_pretty(file).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use noctum_desktop_core::library::{LibraryError, LibraryPath};
    use noctum_selkie::{FACTORY_PATCHES, Multi, ParamId, Program, preset::json};

    use crate::{patch_format::PatchStore, patch_store::open};

    #[test]
    fn a_patch_is_saved_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open_new(&dir);
        let patch = damped(0.9);

        store.save(&path("Bass/Deep"), &patch).unwrap();
        // As the app of its own wrote it.
        assert_eq!(
            fs::read_to_string(dir.path().join("patches/Bass/Deep.selkie")).unwrap(),
            serde_json::to_string_pretty(&json::to_file(&patch, "")).unwrap()
        );
        assert!(!store.is_modified(&patch));
        assert!(store.is_modified(&Multi::default()));

        let store = open_new(&dir);
        let found = store.resolve("deep").unwrap();
        assert_eq!(found, path("Bass/Deep"));
        assert_eq!(store.load_patch(found.as_str()), Ok(patch));
    }

    #[test]
    fn the_factory_patches_load_from_a_read_only_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open_new(&dir);

        assert_eq!(store.snapshot().patches().len(), FACTORY_PATCHES.len());
        for factory in &FACTORY_PATCHES {
            let found = path(&format!("Factory/{}", factory.path));
            assert_eq!(
                store.load_patch(found.as_str()),
                Ok(factory.program().into()),
                "{found}"
            );
            assert!(matches!(
                store.save(&found, &Multi::default()),
                Err(LibraryError::ReadOnly(_))
            ));
        }
    }

    #[test]
    fn opening_again_writes_over_no_patch() {
        let dir = tempfile::tempdir().unwrap();
        // The user's own, under the name of a factory one.
        open_new(&dir)
            .save(&path("Bass/Round Bass"), &damped(0.9))
            .unwrap();
        // A factory file changed by hand, and one removed.
        let changed = dir
            .path()
            .join("patches/Factory/Bass/008-BASS-Round Bass.selkie");
        fs::write(&changed, "changed").unwrap();
        let removed = dir
            .path()
            .join("patches/Factory/Mallet/024-MALLET-Marimba Phase.selkie");
        fs::remove_file(&removed).unwrap();

        let store = open_new(&dir);

        assert_eq!(store.load_patch("Bass/Round Bass"), Ok(damped(0.9)));
        assert_eq!(fs::read_to_string(&changed).unwrap(), "changed");
        assert!(!removed.exists());
    }

    fn open_new(dir: &TempDir) -> PatchStore {
        open(dir.path())
    }

    fn damped(damping: f32) -> Multi {
        let mut patch = Program::default();
        patch.set_param(ParamId::ResonatorDamping, damping);
        patch.into()
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
