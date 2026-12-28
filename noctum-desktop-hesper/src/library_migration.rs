//! Moves a library from before folders into them, once.
//!
//! Patches used to lie side by side in `patches/`, the factory ones told apart
//! by their names, and `ai_patches.json` listed those an AI had made. The log
//! written afterwards is what stops this from running again, so that a patch of
//! the user's with a factory-like name is never swept into `Factory/` later.

use std::{collections::BTreeSet, path::Path};

use serde::Serialize;

use noctum_desktop_core::library::{ItemKind, LibraryPath, LibraryStore};

use crate::patch_store::{factory_folder, factory_name_bank};

const LOG_FILE: &str = "library-migration.json";
/// The former list of AI-made patches. Left in place for older builds.
const AI_PATCHES_FILE: &str = "ai_patches.json";

#[derive(Default, Serialize)]
struct Log {
    moved: Vec<Move>,
    /// Factory files whose place was already taken.
    left: Vec<String>,
}

#[derive(Serialize)]
struct Move {
    from: String,
    to: LibraryPath,
}

pub fn migrate(config_dir: &Path, library: &mut LibraryStore) {
    let log_path = config_dir.join(LOG_FILE);
    if log_path.exists() {
        return;
    }
    let mut log = Log::default();
    let failed = move_factory_patches(library, &mut log);
    carry_ai_marks(config_dir, library);
    if !log.moved.is_empty() {
        eprintln!(
            "Moved {} factory patches into the Factory folder",
            log.moved.len()
        );
    }
    // Without the log the next start tries again.
    if failed {
        return;
    }
    let written = serde_json::to_string_pretty(&log)
        .map_err(std::io::Error::other)
        .and_then(|json| std::fs::write(&log_path, json));
    if let Err(error) = written {
        eprintln!("Cannot write {}: {error}", log_path.display());
    }
}

/// Returns whether any move failed.
fn move_factory_patches(library: &LibraryStore, log: &mut Log) -> bool {
    let mut failed = false;
    let top = LibraryPath::root();
    for path in library.scan().patches_in(&top) {
        let Some(folder) = factory_name_bank(path.name()).and_then(factory_folder) else {
            continue;
        };
        let Ok(target) = folder.join(path.name()) else {
            continue;
        };
        if library.exists(ItemKind::Patch, &target) {
            log.left.push(path.to_string());
            continue;
        }
        let moved =
            std::fs::create_dir_all(library.file_path(ItemKind::Folder, &folder)).and_then(|()| {
                std::fs::rename(
                    library.file_path(ItemKind::Patch, path),
                    library.file_path(ItemKind::Patch, &target),
                )
            });
        match moved {
            Ok(()) => log.moved.push(Move {
                from: path.to_string(),
                to: target,
            }),
            Err(error) => {
                eprintln!("Cannot move {path} to {target}: {error}");
                failed = true;
            }
        }
    }
    failed
}

fn carry_ai_marks(config_dir: &Path, library: &mut LibraryStore) {
    let names: BTreeSet<String> = std::fs::read_to_string(config_dir.join(AI_PATCHES_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let snapshot = library.scan();
    for name in names {
        if let Ok(path) = snapshot.resolve(&name) {
            library.mark_ai_made(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use noctum_desktop_core::library::{ItemKind, LibraryPath, LibraryStore};

    use crate::library_migration::{LOG_FILE, migrate};

    #[test]
    fn factory_files_move_into_their_folders_once() {
        let root = tempfile::tempdir().unwrap();
        let patches = root.path().join("patches");
        std::fs::create_dir_all(&patches).unwrap();
        for name in ["F1-001-Pad", "F5-002-Brass", "F6-003-Lead", "Mine"] {
            std::fs::write(patches.join(format!("{name}.json")), name).unwrap();
        }
        std::fs::write(root.path().join("ai_patches.json"), r#"["Mine", "Gone"]"#).unwrap();
        let mut library = LibraryStore::open(root.path(), "json");

        migrate(root.path(), &mut library);

        let found = library.scan();
        assert_eq!(
            found.patches(),
            [
                "Factory/Prophet-08/Bank 1/F5-002-Brass",
                "Factory/Prophet-08/Bank 2/F6-003-Lead",
                "Factory/Prophet-Rev2/Bank 1/F1-001-Pad",
                "Mine",
            ]
            .map(path)
        );
        assert!(library.is_ai_made(&path("Mine")));
        assert_eq!(library.read(&found.patches()[2]).unwrap(), "F1-001-Pad");
        assert!(root.path().join(LOG_FILE).exists());

        // A factory-like name of the user's, made later, stays where it is.
        library.write(&path("F1-002-Mine"), "mine").unwrap();
        migrate(root.path(), &mut library);
        assert!(library.exists(ItemKind::Patch, &path("F1-002-Mine")));
    }

    #[test]
    fn a_taken_place_is_never_written_over() {
        let root = tempfile::tempdir().unwrap();
        let mut library = LibraryStore::open(root.path(), "json");
        let slot = path("Factory/Prophet-Rev2/Bank 1/F1-001-Pad");
        library.write_factory(&slot, "new").unwrap();
        library.write(&path("F1-001-Pad"), "old").unwrap();

        migrate(root.path(), &mut library);

        assert_eq!(library.read(&slot).unwrap(), "new");
        assert_eq!(library.read(&path("F1-001-Pad")).unwrap(), "old");
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
