//! Where Talos's programs come from: its library with the factory kits.

use std::path::Path;

use noctum_desktop_core::library::{FACTORY_FOLDER, LibraryError, LibraryPath, LibraryStore};
use noctum_talos::{FACTORY_KITS, ProgramFile};

use crate::patch_format::PatchStore;

/// The library in Talos's folder `dir`, with the factory kits.
pub fn open(dir: &Path) -> PatchStore {
    PatchStore::open(dir, |_, library| {
        if let Err(error) = install_factory(library) {
            eprintln!("Could not install the factory kits: {error}");
        }
    })
}

/// Puts each factory kit that the library has not had yet into the factory folder. The
/// files are the user's from then on: none is written again, so changing, renaming or
/// removing one sticks.
fn install_factory(library: &mut LibraryStore) -> Result<(), LibraryError> {
    for factory in &FACTORY_KITS {
        let path = LibraryPath::parse(&format!("{FACTORY_FOLDER}/{}", factory.name))?;
        library.install_factory(&path, &to_json(&ProgramFile::from(&factory.program()))?)?;
    }
    Ok(())
}

/// The programs in the order that Program Change numbers them in: the factory kits,
/// then the user's, each as the browser lists them.
pub fn numbered(store: &PatchStore) -> Vec<LibraryPath> {
    let mut paths = store.snapshot().patches().to_vec();
    paths.sort_by_key(|path| !path.is_factory());
    paths
}

fn to_json(file: &ProgramFile) -> Result<String, LibraryError> {
    Ok(serde_json::to_string_pretty(file).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use noctum_desktop_core::library::{LibraryError, LibraryPath};
    use noctum_talos::{FACTORY_KITS, Program};

    use crate::patch_store::{numbered, open};

    #[test]
    fn a_program_is_saved_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(dir.path());
        let program = quiet();
        store.save(&path("Mine/Quiet"), &program).unwrap();
        assert!(dir.path().join("patches/Mine/Quiet.talos").exists());
        assert!(!store.is_modified(&program));
        assert!(store.is_modified(&Program::default()));

        let store = open(dir.path());
        let found = store.resolve("quiet").unwrap();
        assert_eq!(found, path("Mine/Quiet"));
        assert_eq!(store.load_patch(found.as_str()), Ok(program));
    }

    #[test]
    fn the_factory_kits_load_from_a_read_only_folder_and_come_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(dir.path());
        store.save(&path("A First Name"), &quiet()).unwrap();
        for factory in &FACTORY_KITS {
            let found = path(&format!("Factory/{}", factory.name));
            assert_eq!(store.load_patch(found.as_str()), Ok(factory.program()));
            assert!(matches!(
                store.save(&found, &quiet()),
                Err(LibraryError::ReadOnly(_))
            ));
        }
        let numbered = numbered(&store);
        assert_eq!(numbered.len(), FACTORY_KITS.len() + 1);
        assert_eq!(numbered[FACTORY_KITS.len()], path("A First Name"));
    }

    #[test]
    fn opening_again_writes_over_no_program() {
        let dir = tempfile::tempdir().unwrap();
        drop(open(dir.path()));
        let factory = dir.path().join("patches/Factory");
        fs::write(factory.join("Club.talos"), "changed").unwrap();
        fs::remove_file(factory.join("Dust.talos")).unwrap();
        drop(open(dir.path()));
        let club = fs::read_to_string(factory.join("Club.talos")).unwrap();
        assert_eq!(club, "changed");
        assert!(!factory.join("Dust.talos").exists());
    }

    fn quiet() -> Program {
        let mut program = Program::default();
        program.kit.level = 0.1;
        program
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
