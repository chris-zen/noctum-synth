//! Where Chimera's patches come from: its library with the factory patches, and the
//! live patch as an older build left it.

use std::path::Path;

use synth_chimera::{FACTORY_PATCHES, PatchFile};
use synth_desktop_core::{
    config::Entries,
    library::{FACTORY_FOLDER, ItemKind, LibraryError, LibraryPath, LibraryStore},
    patches::PatchFormat as _,
};

use crate::patch_format::{ChimeraPatches, PatchStore};

const AUTOSAVE_FILE: &str = "patch.json";

/// The library in Chimera's folder `dir`, with the factory patches.
///
/// `older` are the entries of the config file that this build has no use for. The
/// live patch was among them: it is copied to the autosave the first time.
pub fn open(dir: &Path, older: &Entries) -> PatchStore {
    let mut store = PatchStore::open(dir, |_, library| {
        if let Err(error) = install_factory(library) {
            eprintln!("Could not install the factory patches: {error}");
        }
    });
    if !dir.as_os_str().is_empty() && !dir.join(AUTOSAVE_FILE).exists() {
        copy_live_patch(&mut store, older);
    }
    store
}

/// Puts each factory patch that is not there into the factory folder. A file that is
/// there stays as it is, so that no patch is ever written over; removing one brings
/// the current version back at the next start.
fn install_factory(library: &mut LibraryStore) -> Result<(), LibraryError> {
    for factory in &FACTORY_PATCHES {
        let path = LibraryPath::parse(&format!("{FACTORY_FOLDER}/{}", factory.path))?;
        if !library.exists(ItemKind::Patch, &path) {
            library.write_factory(&path, &to_json(&PatchFile::from(&factory.program()))?)?;
        }
    }
    Ok(())
}

/// The config file named the library patch that the live one came from, but not what
/// it was then, so it is taken from the library.
fn copy_live_patch(store: &mut PatchStore, older: &Entries) {
    let read = |file: &serde_json::Value| serde_json::from_value::<PatchFile>(file.clone()).ok();
    let Some(patch) = older
        .get("patch")
        .and_then(read)
        .and_then(ChimeraPatches::from_file)
    else {
        return;
    };
    if let Some(name) = older.get("loaded_patch").and_then(|name| name.as_str())
        && let Ok(path) = store.resolve(name)
        && let Ok(baseline) = store.load_patch(path.as_str())
    {
        store.set_loaded_patch(path.as_str(), &baseline);
    }
    store.save_autosave(&patch);
}

fn to_json(file: &PatchFile) -> Result<String, LibraryError> {
    Ok(serde_json::to_string_pretty(file).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use tempfile::TempDir;

    use synth_chimera::{FACTORY_PATCHES, Multi, ParamId, PatchFile, Program};
    use synth_desktop_core::{
        config::Entries,
        library::{LibraryError, LibraryPath},
    };

    use crate::{patch_format::PatchStore, patch_store::open};

    #[test]
    fn a_patch_is_saved_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open_new(&dir);
        let patch = damped(0.9);

        store.save(&path("Bass/Deep"), &patch).unwrap();
        // As the app of its own wrote it.
        assert_eq!(
            fs::read_to_string(dir.path().join("patches/Bass/Deep.chimera")).unwrap(),
            serde_json::to_string_pretty(&PatchFile::from(&patch)).unwrap()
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
        let changed = dir.path().join("patches/Factory/Bass/Round Bass.chimera");
        fs::write(&changed, "changed").unwrap();
        let removed = dir
            .path()
            .join("patches/Factory/Mallet/Marimba Phase.chimera");
        fs::remove_file(&removed).unwrap();

        let store = open_new(&dir);

        assert_eq!(store.load_patch("Bass/Round Bass"), Ok(damped(0.9)));
        assert_eq!(fs::read_to_string(&changed).unwrap(), "changed");
        assert!(removed.is_file());
    }

    #[test]
    fn the_live_patch_of_an_older_build_is_copied_once() {
        let dir = tempfile::tempdir().unwrap();
        open_new(&dir)
            .save(&path("Bass/Deep"), &damped(0.9))
            .unwrap();
        let older = older(json!({
            "patch": PatchFile::from(&damped(0.2)),
            "loaded_patch": "Bass/Deep",
        }));

        let store = open(dir.path(), &older);
        let (patch, name, baseline) = store.load_autosave().unwrap();
        assert_eq!(patch, damped(0.2));
        assert_eq!(name, "Bass/Deep");
        assert_eq!(baseline, Some(damped(0.9)));

        // What was done since is not undone at the next start.
        store.save_autosave(&damped(0.5));
        let store = open(dir.path(), &older);
        assert_eq!(store.load_autosave().unwrap().0, damped(0.5));
    }

    #[test]
    fn a_live_patch_whose_library_patch_is_gone_is_copied_without_a_name() {
        for loaded in [json!("Bass/Gone"), json!(null), json!(7)] {
            let dir = tempfile::tempdir().unwrap();
            let older = older(json!({
                "patch": PatchFile::from(&damped(0.2)),
                "loaded_patch": loaded,
            }));
            let store = open(dir.path(), &older);
            let (patch, name, baseline) = store.load_autosave().unwrap();
            assert_eq!((patch, name.as_str(), baseline), (damped(0.2), "", None));
        }
    }

    #[test]
    fn a_live_patch_that_cannot_be_read_is_left_alone() {
        for patch in [json!(null), json!("?"), json!({ "schema_version": 200 })] {
            let dir = tempfile::tempdir().unwrap();
            let store = open(dir.path(), &older(json!({ "patch": patch })));
            assert!(store.load_autosave().is_none());
        }
    }

    fn open_new(dir: &TempDir) -> PatchStore {
        open(dir.path(), &Entries::new())
    }

    fn older(entries: serde_json::Value) -> Entries {
        match entries {
            serde_json::Value::Object(entries) => entries,
            _ => unreachable!(),
        }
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
