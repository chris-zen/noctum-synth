//! The Rev2's side of its patch store, which is the desktop host's: where it
//! opens, the factory banks, and the library names of received programs.

use std::path::Path;

use synth_desktop_core::{
    library::{ItemKind, LibraryPath, LibraryStore},
    patches::{PatchFormat, store::PatchStore},
};
use synth_prophet::rev2::Program;

use crate::{config::app_dir, library_migration, patch_format::Rev2Patches};

const FACTORY_BANK_MIN: u8 = 1;
const FACTORY_BANK_MAX: u8 = 6;
const FACTORY_PROGRAM_MIN: u8 = 1;
const FACTORY_PROGRAM_MAX: u8 = 128;
/// Banks F1 to F4 are the Rev2's; F5 and F6 are the Prophet '08's two.
pub(crate) const REV2_FACTORY_BANKS: u8 = 4;
const REV2_FACTORY_FOLDER: &str = "Factory/Prophet-Rev2";
const P08_FACTORY_FOLDER: &str = "Factory/Prophet-08";
/// Where received programs without a factory slot go.
const IMPORTS_FOLDER: &str = "Imports";

pub type PatchManager = PatchStore<Rev2Patches>;

/// The library in the app folder.
pub(crate) fn open() -> PatchManager {
    match app_dir() {
        Some(dir) => open_at(&dir),
        None => open_at(Path::new("")),
    }
}

/// The library in the app folder `config_dir`, migrated if it predates folders.
pub(crate) fn open_at(config_dir: &Path) -> PatchManager {
    PatchStore::open(config_dir, library_migration::migrate)
}

/// The library folder of factory bank `bank` (1 to 6).
pub(crate) fn factory_folder(bank: u8) -> Option<LibraryPath> {
    if !(FACTORY_BANK_MIN..=FACTORY_BANK_MAX).contains(&bank) {
        return None;
    }
    let folder = match bank.checked_sub(REV2_FACTORY_BANKS) {
        Some(p08 @ 1..) => format!("{P08_FACTORY_FOLDER}/Bank {p08}"),
        _ => format!("{REV2_FACTORY_FOLDER}/Bank {bank}"),
    };
    LibraryPath::parse(&folder).ok()
}

pub(crate) fn factory_patch_path(bank: u8, program: u8, title: &str) -> Option<LibraryPath> {
    let name = format!(
        "{}-{}",
        factory_slot_slug(bank, program)?,
        patch_filename(title)
    );
    factory_folder(bank)?.join(&name).ok()
}

/// Where a received program without a factory slot is stored.
pub(crate) fn import_path(title: &str) -> Option<LibraryPath> {
    LibraryPath::parse(IMPORTS_FOLDER)
        .ok()?
        .join(&patch_filename(title))
        .ok()
}

pub(crate) fn factory_slot_slug(bank: u8, program: u8) -> Option<String> {
    if !(FACTORY_BANK_MIN..=FACTORY_BANK_MAX).contains(&bank)
        || !(FACTORY_PROGRAM_MIN..=FACTORY_PROGRAM_MAX).contains(&program)
    {
        return None;
    }
    Some(format!("F{bank}-{program:03}"))
}

/// The bank of a name following the factory pattern `F<bank 1-6>-<NNN>`, alone
/// or followed by `-<title>`.
pub(crate) fn factory_name_bank(name: &str) -> Option<u8> {
    let bytes = name.as_bytes();
    let matches = bytes.len() >= 6
        && bytes[0] == b'F'
        && (b'1'..=b'6').contains(&bytes[1])
        && bytes[2] == b'-'
        && bytes[3..6].iter().all(u8::is_ascii_digit)
        && bytes.get(6).is_none_or(|&byte| byte == b'-');
    matches.then(|| bytes[1] - b'0')
}

pub(crate) fn patch_filename(title: &str) -> String {
    let sanitized = sanitize_filename(title);
    if sanitized.is_empty() {
        "Patch".to_string()
    } else {
        sanitized
    }
}

fn sanitize_filename(name: &str) -> String {
    let mut output = String::with_capacity(name.len());
    let mut separator = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
            output.push(character);
            separator = false;
        } else if !separator && !output.is_empty() {
            output.push('_');
            separator = true;
        }
    }
    output.trim_end_matches('_').to_string()
}

pub(crate) fn load_factory_slot(bank: u8, program: u8) -> Option<Program> {
    let (_, patch) = read_factory_slot(bank, program).ok()?;
    Some(patch)
}

/// The patch in a factory slot and its path, or why there is none. `bank` and
/// `program` count from 1.
pub(crate) fn read_factory_slot(bank: u8, program: u8) -> Result<(LibraryPath, Program), String> {
    let config_dir = app_dir().ok_or("there is no folder for the library")?;
    read_factory_slot_from_dir(&config_dir, bank, program)
}

/// Reads the folder alone, so the MIDI thread needs no scan of the library.
fn read_factory_slot_from_dir(
    config_dir: &Path,
    bank: u8,
    program: u8,
) -> Result<(LibraryPath, Program), String> {
    let slug = factory_slot_slug(bank, program)
        .ok_or_else(|| format!("there is no factory bank {bank} program {program}"))?;
    let path = find_factory_slot(config_dir, bank, &slug)
        .ok_or_else(|| format!("the library has no patch {slug}"))?;
    let library = LibraryStore::open(config_dir, Rev2Patches::EXTENSION);
    let patch = library
        .read(&path)
        .map_err(|error| error.to_string())
        .and_then(|contents| Rev2Patches::parse(&contents))
        .map_err(|reason| format!("patch {path} could not be read: {reason}"))?;
    Ok((path, patch))
}

fn find_factory_slot(config_dir: &Path, bank: u8, slug: &str) -> Option<LibraryPath> {
    let prefix = format!("{slug}-");
    let folder = factory_folder(bank)?;
    let library = LibraryStore::open(config_dir, Rev2Patches::EXTENSION);
    std::fs::read_dir(library.file_path(ItemKind::Folder, &folder))
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?;
            (path.extension().and_then(|ext| ext.to_str()) == Some(Rev2Patches::EXTENSION)
                && (stem == slug || stem.starts_with(&prefix)))
            .then(|| folder.join(stem).ok())?
        })
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use synth_core::sequencer::{PatternEdit, RowSettings};
    use synth_desktop_core::{library::LibraryPath, patches::PatchFormat};
    use synth_prophet::rev2::{LayerMode, Patch, Program};

    use crate::{
        patch_format::Rev2Patches,
        patch_store::{
            PatchManager, factory_name_bank, factory_patch_path, open_at, patch_filename,
            read_factory_slot_from_dir,
        },
    };

    #[test]
    fn manager_tracks_the_full_program_baseline() {
        let (_root, mut manager) = empty();
        let baseline = Program::default();
        manager.set_loaded_patch("Bass/preset", &baseline);
        let mut changed = baseline.clone();
        changed.layer_b.filter.resonance = 0.75;
        assert!(manager.is_modified(&changed));
    }

    #[test]
    fn save_load_and_autosave_preserve_full_program_state() {
        let (_root, mut manager) = empty();
        let mut patch = Program::from(Patch {
            mode: LayerMode::Split,
            split_point: 48,
            ..Patch::default()
        });
        patch.layer_b.filter.cutoff = 8_000.0;
        let without_rows = patch.clone();
        patch
            .patterns
            .layer_b
            .selected_mut()
            .apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            });
        assert!(!Rev2Patches::same(&without_rows, &patch));

        manager.save(&path("Mine/roundtrip"), &patch).unwrap();
        assert!(Rev2Patches::same(
            &manager.load_patch("Mine/roundtrip").unwrap(),
            &patch
        ));
        manager.save_autosave(&patch);
        let (restored, loaded_name, baseline) = manager.load_autosave().unwrap();
        assert!(Rev2Patches::same(&restored, &patch));
        assert_eq!(loaded_name, "Mine/roundtrip");
        assert!(Rev2Patches::same(&baseline.unwrap(), &patch));
    }

    #[test]
    fn factory_slot_files_are_found_by_bank_and_program() {
        let (root, mut manager) = empty();
        let patch = Program::from(Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        });
        let slot = factory_patch_path(1, 1, "Init").unwrap();
        manager.import(&slot, &patch).unwrap();
        let p08 = factory_patch_path(5, 1, "Pad").unwrap();
        assert_eq!(p08.as_str(), "Factory/Prophet-08/Bank 1/F5-001-Pad");
        let (found, stored) = read_factory_slot_from_dir(root.path(), 1, 1).unwrap();
        assert_eq!(found, slot);
        assert_eq!(stored.mode, LayerMode::Stack);
        assert!(read_factory_slot_from_dir(root.path(), 1, 2).is_err());
        assert_eq!(patch_filename(""), "Patch");
        assert_eq!(factory_name_bank("F6-128"), Some(6));
        assert_eq!(factory_name_bank("F7-001-x"), None);
        assert_eq!(factory_name_bank("F1-0010"), None);
    }

    fn empty() -> (TempDir, PatchManager) {
        let root = tempfile::tempdir().unwrap();
        let manager = open_at(root.path());
        (root, manager)
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
