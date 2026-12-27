//! The loaded patch, its autosave, and the Rev2's use of the patch library.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use synth_desktop_core::library::{
    ItemKind, LibraryError, LibraryPath, LibraryStore, ResolveError, Snapshot,
    ui::{Change, Item},
};
use synth_prophet::rev2::{PATCH_SCHEMA_VERSION, PatchFile, Program};

use crate::{config::app_dir, library_migration};

const PATCH_EXTENSION: &str = "json";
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

pub struct PatchManager {
    /// Library path of the loaded patch; empty for none.
    pub(crate) loaded_name: String,
    pub(crate) baseline: Option<Program>,
    pub(crate) library: LibraryStore,
    /// The library as of the last [`Self::refresh`].
    snapshot: Arc<Snapshot>,
    /// The list the loaded patch was picked from, for stepping to the next.
    browse_list: Vec<LibraryPath>,
    config_dir: PathBuf,
    /// Why the last patch chosen in the app or by MIDI did not load.
    pub load_error: Option<String>,
}

impl PatchManager {
    pub fn new() -> Self {
        match app_dir() {
            Some(dir) => Self::at(&dir),
            None => Self::at(Path::new("")),
        }
    }

    /// The library in the app folder `config_dir`, migrated if it predates
    /// folders.
    pub fn at(config_dir: &Path) -> Self {
        let mut library = LibraryStore::open(config_dir, PATCH_EXTENSION);
        if !config_dir.as_os_str().is_empty() {
            library_migration::migrate(config_dir, &mut library);
        }
        let snapshot = Arc::new(library.scan());
        Self {
            loaded_name: String::new(),
            baseline: None,
            library,
            snapshot,
            browse_list: Vec::new(),
            config_dir: config_dir.to_path_buf(),
            load_error: None,
        }
    }

    pub fn refresh(&mut self) {
        self.snapshot = Arc::new(self.library.scan());
    }

    /// Cheap to clone, so a list can be drawn while patches are loaded.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.clone()
    }

    pub fn restore_autosave_metadata(&mut self, loaded_name: &str, baseline: Option<Program>) {
        // Autosaves from before folders name a patch without its path.
        let found = self.snapshot.resolve(loaded_name).ok();
        self.loaded_name = found.map(LibraryPath::to_string).unwrap_or_default();
        // A mix of two patches has no name, but was modified.
        let known = !self.loaded_name.is_empty() || loaded_name.is_empty();
        self.baseline = baseline.filter(|_| known);
    }

    /// Puts back the preset name that went with a program from the history. The
    /// baseline is what the file holds now, so the modified mark stays true.
    pub fn restore_loaded_name(&mut self, name: &str, patch: &Program) {
        let found = self.snapshot.resolve(name).ok().map(LibraryPath::to_string);
        match found.and_then(|path| Some((self.load_patch(&path).ok()?, path))) {
            Some((stored, path)) => {
                self.set_loaded_patch(&path, &stored);
            }
            None => self.set_loaded_patch("", patch),
        }
    }

    pub fn set_loaded_patch(&mut self, path: &str, patch: &Program) {
        self.loaded_name = path.to_string();
        self.load_error = None;
        self.baseline = (!path.is_empty()).then(|| patch.clone());
    }

    /// Notes that a layer of `before` was replaced by one of another patch. The
    /// mix is an unsaved program, so that Save asks for a name, and counts as
    /// modified.
    pub fn set_mixed(&mut self, before: Program) {
        self.loaded_name.clear();
        self.load_error = None;
        self.baseline.get_or_insert(before);
    }

    pub fn loaded_path(&self) -> Option<LibraryPath> {
        LibraryPath::parse(&self.loaded_name)
            .ok()
            .filter(|path| !path.is_root())
    }

    /// Where the user's own saves go by default: beside the loaded patch, or
    /// the top of the library.
    pub fn save_folder(&self) -> LibraryPath {
        self.loaded_path()
            .filter(|path| !path.is_factory())
            .map_or_else(LibraryPath::root, |path| path.parent())
    }

    /// The loaded patch, if Save may write over it: not a factory one.
    pub fn save_in_place(&self) -> Option<LibraryPath> {
        self.loaded_path().filter(|path| !path.is_factory())
    }

    pub fn is_program_modified(&self, current: &Program) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|baseline| !patches_equal(baseline, current))
    }

    /// The patch of that path, however its case is written.
    pub fn existing(&self, path: &LibraryPath) -> Option<&LibraryPath> {
        self.snapshot
            .patches()
            .iter()
            .find(|found| found.as_str().eq_ignore_ascii_case(path.as_str()))
    }

    pub fn write_patch(
        &mut self,
        path: &LibraryPath,
        patch: &Program,
    ) -> Result<LibraryPath, LibraryError> {
        let written = self.library.write(path, &patch_json(patch)?)?;
        self.refresh();
        Ok(written)
    }

    pub fn save_program(
        &mut self,
        path: &LibraryPath,
        patch: &Program,
    ) -> Result<LibraryPath, LibraryError> {
        let written = self.write_patch(path, patch)?;
        self.set_loaded_patch(written.as_str(), patch);
        Ok(written)
    }

    /// [`Self::save_program`] from Save As. Replacing another patch makes it
    /// the user's, whoever made it.
    pub fn save_as(
        &mut self,
        path: &LibraryPath,
        patch: &Program,
    ) -> Result<LibraryPath, LibraryError> {
        let another = path.as_str() != self.loaded_name;
        let written = self.save_program(path, patch)?;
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

    /// Stores a received program. A factory slot is replaced; elsewhere a
    /// patch of the same name is kept and the new one numbered. Call
    /// [`Self::refresh`] after the last one.
    pub fn import(
        &mut self,
        path: &LibraryPath,
        patch: &Program,
    ) -> Result<LibraryPath, LibraryError> {
        let json = patch_json(patch)?;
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

    pub fn save_program_autosave(&self, patch: &Program) {
        let file = AutosaveFile {
            schema_version: PATCH_SCHEMA_VERSION,
            patch: PatchFile::from(patch),
            loaded_name: self.loaded_name.clone(),
            baseline: self.baseline.as_ref().map(PatchFile::from),
            // Read by builds from before the name field became a button.
            save_name: self
                .loaded_path()
                .map(|path| path.name().to_owned())
                .unwrap_or_default(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&file) {
            let _ = std::fs::write(self.config_dir.join("patch.json"), json);
        }
    }

    pub fn load_autosave(&self) -> Option<(Program, String, Option<Program>)> {
        let contents = std::fs::read_to_string(self.config_dir.join("patch.json")).ok()?;
        let file = serde_json::from_str::<AutosaveFile>(&contents).ok()?;
        if file.schema_version > PATCH_SCHEMA_VERSION {
            return None;
        }
        Some((
            file.patch.into_program()?,
            file.loaded_name,
            file.baseline.and_then(PatchFile::into_program),
        ))
    }

    /// Remembers that an AI wrote this patch.
    pub fn mark_ai_created(&mut self, path: &LibraryPath) {
        self.library.mark_ai_made(path);
    }

    /// Whether the app may delete the patch at `path`: an AI created it.
    #[cfg(test)]
    pub fn is_ai_created(&self, path: &str) -> bool {
        LibraryPath::parse(path).is_ok_and(|path| self.library.is_ai_made(&path))
    }

    /// Keeps up with a patch or folder that was moved or trashed.
    pub fn follow(&mut self, change: &Change) {
        self.browse_list = std::mem::take(&mut self.browse_list)
            .into_iter()
            .filter_map(|path| change.follow(&Item::patch(path)))
            .collect();
        let Some(loaded) = self.loaded_path() else {
            return;
        };
        match change.follow(&Item::patch(loaded)) {
            Some(path) => self.loaded_name = path.to_string(),
            // The program stays, as an unsaved one.
            None => {
                self.loaded_name.clear();
                self.baseline = None;
            }
        }
    }

    /// The program in the file of `path`, or why it cannot be read.
    pub fn load_patch(&self, path: &str) -> Result<Program, String> {
        let read = || {
            let path = LibraryPath::parse(path).map_err(|error| error.to_string())?;
            let contents = self
                .library
                .read(&path)
                .map_err(|error| error.to_string())?;
            parse_patch(&contents)
        };
        read().map_err(|reason| format!("Patch {path:?} could not be read: {reason}"))
    }

    /// The patch meant by `name`, a path or an unambiguous bare name.
    pub fn resolve(&self, name: &str) -> Result<LibraryPath, ResolveError> {
        self.snapshot.resolve(name).cloned()
    }

    pub fn set_browse_list(&mut self, list: Vec<LibraryPath>) {
        self.browse_list = list;
    }

    /// The patch `delta` steps from the loaded one in the list it was picked
    /// from, else in its folder, or in the whole library when none is loaded.
    pub fn adjacent_patch_name(&self, delta: isize) -> Option<String> {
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
            .position(|path| path.as_str() == self.loaded_name)
            .unwrap_or(0);
        let next = (index as isize + delta).rem_euclid(names.len() as isize) as usize;
        Some(names[next].to_string())
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AutosaveFile {
    schema_version: u8,
    patch: PatchFile,
    #[serde(default)]
    loaded_name: String,
    #[serde(default)]
    baseline: Option<PatchFile>,
    #[serde(default)]
    save_name: String,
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
    let library = LibraryStore::open(config_dir, PATCH_EXTENSION);
    let patch = library
        .read(&path)
        .map_err(|error| error.to_string())
        .and_then(|contents| parse_patch(&contents))
        .map_err(|reason| format!("patch {path} could not be read: {reason}"))?;
    Ok((path, patch))
}

fn find_factory_slot(config_dir: &Path, bank: u8, slug: &str) -> Option<LibraryPath> {
    let prefix = format!("{slug}-");
    let folder = factory_folder(bank)?;
    let library = LibraryStore::open(config_dir, PATCH_EXTENSION);
    std::fs::read_dir(library.file_path(ItemKind::Folder, &folder))
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?;
            (path.extension().and_then(|ext| ext.to_str()) == Some(PATCH_EXTENSION)
                && (stem == slug || stem.starts_with(&prefix)))
            .then(|| folder.join(stem).ok())?
        })
}

fn patch_json(patch: &Program) -> Result<String, LibraryError> {
    serde_json::to_string_pretty(&PatchFile::from(patch))
        .map_err(|error| LibraryError::Io(std::io::Error::other(error)))
}

fn parse_patch(contents: &str) -> Result<Program, String> {
    let file: PatchFile = serde_json::from_str(contents).map_err(|error| error.to_string())?;
    file.into_program()
        .ok_or_else(|| "this version of the app does not support it".to_owned())
}

fn patches_equal(a: &Program, b: &Program) -> bool {
    let json = |program: &Program| serde_json::to_string(&PatchFile::from(program)).ok();
    json(a) == json(b)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use synth_core::sequencer::{PatternEdit, RowSettings};
    use synth_desktop_core::library::{
        LibraryPath,
        ui::{Change, Item},
    };
    use synth_prophet::rev2::{LayerMode, Patch, Program};

    use crate::patch_store::{
        PatchManager, factory_name_bank, factory_patch_path, patch_filename, patches_equal,
        read_factory_slot_from_dir,
    };

    #[test]
    fn manager_tracks_the_full_program_baseline() {
        let (_root, mut manager) = empty();
        let baseline = Program::default();
        manager.set_loaded_patch("Bass/preset", &baseline);
        let mut changed = baseline.clone();
        changed.layer_b.filter.resonance = 0.75;
        assert!(manager.is_program_modified(&changed));
    }

    #[test]
    fn the_loaded_patch_follows_a_move_and_is_unsaved_once_trashed() {
        let (root, mut manager) = empty();
        let patch = Program::default();
        manager.write_patch(&path("Ideas/Pad"), &patch).unwrap();
        manager.set_loaded_patch("Ideas/Pad", &patch);
        manager.set_browse_list(vec![path("Ideas/Pad"), path("Keys")]);

        let folder = Item::folder(path("Ideas"));
        manager.follow(&Change::Moved {
            item: folder.clone(),
            to: path("Kept"),
        });
        assert_eq!(manager.loaded_name, "Kept/Pad");

        manager.follow(&Change::Trashed(Item::folder(path("Kept"))));
        assert_eq!(manager.loaded_name, "");
        assert!(manager.baseline.is_none());

        manager.mark_ai_created(&path("Ideas/Pad"));
        // The marks are kept in a file, so they survive a restart.
        assert!(PatchManager::at(root.path()).is_ai_created("Ideas/Pad"));
    }

    #[test]
    fn adjacent_patch_navigation_stays_in_the_folder_and_wraps() {
        let (_root, mut manager) = empty();
        let patch = Program::default();
        for name in ["Bass/a", "Bass/b", "Bass/c", "Seq/d"] {
            manager.write_patch(&path(name), &patch).unwrap();
        }
        manager.set_loaded_patch("Bass/a", &patch);
        assert_eq!(manager.adjacent_patch_name(-1).as_deref(), Some("Bass/c"));
        assert_eq!(manager.adjacent_patch_name(1).as_deref(), Some("Bass/b"));
    }

    #[test]
    fn save_writes_over_the_users_own_patches_only() {
        let (_root, mut manager) = empty();
        let patch = Program::default();
        assert_eq!(manager.save_in_place(), None);
        let factory = factory_patch_path(1, 1, "Pad").unwrap();
        manager.set_loaded_patch(factory.as_str(), &patch);
        assert_eq!(manager.save_in_place(), None);
        assert!(manager.save_folder().is_root());
        manager.set_loaded_patch("Bass/Deep", &patch);
        assert_eq!(manager.save_in_place(), Some(path("Bass/Deep")));
        assert_eq!(manager.save_folder(), path("Bass"));
    }

    #[test]
    fn replacing_an_ai_patch_by_hand_makes_it_the_users() {
        let (_root, mut manager) = empty();
        let patch = Program::default();
        manager.write_patch(&path("Idea"), &patch).unwrap();
        manager.mark_ai_created(&path("Idea"));
        manager.set_loaded_patch("Other", &patch);
        manager.save_as(&path("Idea"), &patch).unwrap();
        assert!(!manager.is_ai_created("Idea"));
    }

    #[test]
    fn stepping_follows_the_list_the_patch_was_picked_from() {
        let (_root, mut manager) = empty();
        let patch = Program::default();
        manager.set_browse_list(["Bass/a", "Seq/d"].map(path).to_vec());
        manager.set_loaded_patch("Seq/d", &patch);
        assert_eq!(manager.adjacent_patch_name(1).as_deref(), Some("Bass/a"));
    }

    #[test]
    fn imports_replace_factory_slots_and_number_the_rest() {
        let (_root, mut manager) = empty();
        let mut patch = Program::default();
        let slot = factory_patch_path(5, 1, "Pad").unwrap();
        assert_eq!(slot.as_str(), "Factory/Prophet-08/Bank 1/F5-001-Pad");
        manager.import(&slot, &patch).unwrap();
        let loose = path("Imports/Pad");
        assert_eq!(manager.import(&loose, &patch).unwrap(), loose);
        assert_eq!(manager.import(&loose, &patch).unwrap(), loose);

        patch.split_point = 48;
        assert_eq!(manager.import(&slot, &patch).unwrap(), slot);
        assert_eq!(
            manager.import(&loose, &patch).unwrap(),
            path("Imports/Pad_2")
        );
        assert_eq!(manager.load_patch(slot.as_str()).unwrap().split_point, 48);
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
        assert!(!patches_equal(&without_rows, &patch));

        manager
            .save_program(&path("Mine/roundtrip"), &patch)
            .unwrap();
        assert!(patches_equal(
            &manager.load_patch("Mine/roundtrip").unwrap(),
            &patch
        ));
        manager.save_program_autosave(&patch);
        let (restored, loaded_name, baseline) = manager.load_autosave().unwrap();
        assert!(patches_equal(&restored, &patch));
        assert_eq!(loaded_name, "Mine/roundtrip");
        assert!(patches_equal(&baseline.unwrap(), &patch));
    }

    #[test]
    fn a_patch_that_cannot_be_read_says_why() {
        let (_root, mut manager) = empty();
        let broken = path("Mine/broken");
        manager.library.write(&broken, "{").unwrap();
        let error = manager.load_patch(broken.as_str()).err().unwrap();
        assert!(error.contains("Mine/broken"), "{error}");
    }

    #[test]
    fn names_from_before_folders_find_their_patch() {
        let (_root, mut manager) = empty();
        let patch = Program::default();
        let factory = factory_patch_path(2, 7, "Pad").unwrap();
        manager.import(&factory, &patch).unwrap();
        manager.refresh();

        manager.restore_autosave_metadata("F2-007-Pad", Some(patch.clone()));
        assert_eq!(manager.loaded_name, factory.as_str());
        manager.restore_loaded_name("F2-007-Pad", &patch);
        assert_eq!(manager.loaded_name, factory.as_str());
        manager.restore_loaded_name("gone", &patch);
        assert_eq!(manager.loaded_name, "");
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
        let manager = PatchManager::at(root.path());
        (root, manager)
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
