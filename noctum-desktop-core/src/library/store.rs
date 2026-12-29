//! The library on disk.
//!
//! The folders are the hierarchy, so changes made outside the app show up at
//! the next scan. Nothing here erases a patch or writes over another one: a
//! removed item goes to the trash, and names that differ only in case are one
//! name, as they are on macOS and Windows.

use std::{
    collections::BTreeSet,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    config::SettingsFile,
    library::{LibraryError, LibraryPath, Snapshot, check_name, index::LibraryIndex},
};

const PATCHES_DIR: &str = "patches";
const TRASH_DIR: &str = "trash";
const INDEX_FILE: &str = "library.json";
/// Kept beside a trashed item; hidden, so no item can have this name.
const ORIGIN_FILE: &str = ".origin.json";
/// Folders deeper than this are not scanned, which also ends link loops.
const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Patch,
    Folder,
}

/// Something in the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashEntry {
    /// What [`LibraryStore::restore`] takes.
    pub id: String,
    pub kind: ItemKind,
    /// Where it was.
    pub path: LibraryPath,
}

/// One instrument's patch library.
pub struct LibraryStore {
    patches_dir: PathBuf,
    trash_dir: PathBuf,
    /// Extension of a patch file, without the dot.
    extension: &'static str,
    index: SettingsFile<LibraryIndex>,
    factory_editable: bool,
}

impl LibraryStore {
    /// Opens the library in an instrument's folder, creating `patches/`. It
    /// always opens: what cannot be done shows when it is tried.
    pub fn open(instrument_dir: &Path, extension: &'static str) -> Self {
        let patches_dir = instrument_dir.join(PATCHES_DIR);
        if let Err(error) = std::fs::create_dir_all(&patches_dir) {
            eprintln!("Cannot create {}: {error}", patches_dir.display());
        }
        Self {
            patches_dir,
            trash_dir: instrument_dir.join(TRASH_DIR),
            extension,
            index: open_index(instrument_dir.join(INDEX_FILE)),
            factory_editable: false,
        }
    }

    /// Lets the factory content be changed like the user's own, or locks it.
    pub fn set_factory_editable(&mut self, editable: bool) {
        self.factory_editable = editable;
    }

    /// Whether `path` is factory content that may not be changed now.
    pub fn is_locked(&self, path: &LibraryPath) -> bool {
        !self.factory_editable && path.is_factory()
    }

    pub fn scan(&self) -> Snapshot {
        let mut folders = Vec::new();
        let mut patches = Vec::new();
        let mut pending = vec![LibraryPath::root()];
        while let Some(folder) = pending.pop() {
            for (name, kind) in self.entries(&folder) {
                let Ok(path) = folder.join(&name) else {
                    continue;
                };
                match kind {
                    ItemKind::Patch => patches.push(path),
                    ItemKind::Folder if path.segments().count() <= MAX_DEPTH => {
                        folders.push(path.clone());
                        pending.push(path);
                    }
                    ItemKind::Folder => {}
                }
            }
        }
        Snapshot::new(folders, patches)
            .with_trash(self.trash_entries())
            .with_factory_editable(self.factory_editable)
    }

    /// The file or directory of an item.
    pub fn file_path(&self, kind: ItemKind, path: &LibraryPath) -> PathBuf {
        match kind {
            ItemKind::Folder => self.patches_dir.join(path.to_relative()),
            ItemKind::Patch => self
                .patches_dir
                .join(path.parent().to_relative())
                .join(self.file_name(kind, path.name())),
        }
    }

    /// Why `action`, a verb such as "save", did not work on an item: words for
    /// the screen, with where on disk the item is.
    pub fn failure(
        &self,
        action: &str,
        kind: ItemKind,
        path: &LibraryPath,
        error: &LibraryError,
    ) -> String {
        let reason = match error {
            LibraryError::Io(io) => match io.kind() {
                ErrorKind::PermissionDenied => "the app is not allowed to write there".to_owned(),
                ErrorKind::ReadOnlyFilesystem => "the disk is read-only".to_owned(),
                ErrorKind::StorageFull => "the disk is full".to_owned(),
                _ => io.to_string(),
            },
            other => other.to_string(),
        };
        let file = self.file_path(kind, path);
        format!("Could not {action} {}: {reason}", file.display())
    }

    pub fn exists(&self, kind: ItemKind, path: &LibraryPath) -> bool {
        self.locate(kind, path).1
    }

    pub fn read(&self, patch: &LibraryPath) -> Result<String, LibraryError> {
        let (found, exists) = self.locate(ItemKind::Patch, patch);
        if !exists {
            return Err(LibraryError::NotFound(patch.clone()));
        }
        Ok(std::fs::read_to_string(
            self.file_path(ItemKind::Patch, &found),
        )?)
    }

    /// Creates or replaces a patch of the user's, with the folders it needs.
    /// Returns its path as the disk spells it.
    pub fn write(
        &mut self,
        patch: &LibraryPath,
        contents: &str,
    ) -> Result<LibraryPath, LibraryError> {
        self.writable(patch)?;
        self.put(patch, contents)
    }

    /// [`Self::write`] for factory content, which only importing may change.
    pub fn write_factory(
        &mut self,
        patch: &LibraryPath,
        contents: &str,
    ) -> Result<LibraryPath, LibraryError> {
        if !patch.is_factory() {
            return Err(LibraryError::InvalidName(patch.to_string()));
        }
        self.put(patch, contents)
    }

    /// Writes a factory patch the first time the library sees it. From then on
    /// the file is left alone, also after it was changed, moved or removed.
    pub fn install_factory(
        &mut self,
        patch: &LibraryPath,
        contents: &str,
    ) -> Result<(), LibraryError> {
        if self.index.installed.contains(patch) {
            return Ok(());
        }
        if !self.exists(ItemKind::Patch, patch) {
            self.write_factory(patch, contents)?;
        }
        self.index.installed.insert(patch.clone());
        self.index.save();
        Ok(())
    }

    pub fn create_folder(&mut self, folder: &LibraryPath) -> Result<LibraryPath, LibraryError> {
        self.writable(folder)?;
        let created = self.vacant(ItemKind::Folder, folder, None)?;
        std::fs::create_dir_all(self.file_path(ItemKind::Folder, &created))?;
        Ok(created)
    }

    /// Moves or renames a patch or a folder.
    pub fn move_item(
        &mut self,
        kind: ItemKind,
        from: &LibraryPath,
        to: &LibraryPath,
    ) -> Result<LibraryPath, LibraryError> {
        let from = self.changeable(kind, from)?;
        self.writable(to)?;
        let parent = self.locate(ItemKind::Folder, &to.parent()).0;
        let to = parent.join(to.name())?;
        if to == from {
            return Ok(to);
        }
        if kind == ItemKind::Folder && to.is_within(&from) {
            return Err(LibraryError::IntoItself(from));
        }
        let to = self.vacant(kind, &to, Some(&from))?;
        std::fs::create_dir_all(self.file_path(ItemKind::Folder, &parent))?;
        std::fs::rename(self.file_path(kind, &from), self.file_path(kind, &to))?;
        self.index.relocate(kind, &from, &to);
        self.index.save();
        Ok(to)
    }

    /// Copies a patch, a factory one included, to a new one of the user's.
    pub fn duplicate(
        &mut self,
        from: &LibraryPath,
        to: &LibraryPath,
    ) -> Result<LibraryPath, LibraryError> {
        let contents = self.read(from)?;
        self.writable(to)?;
        let to = self.vacant(ItemKind::Patch, to, None)?;
        self.put(&to, &contents)
    }

    /// Moves a patch, or a folder with all it holds, to the trash.
    pub fn trash(
        &mut self,
        kind: ItemKind,
        path: &LibraryPath,
    ) -> Result<TrashEntry, LibraryError> {
        let path = self.changeable(kind, path)?;
        let (id, holder) = self.new_trash_folder()?;
        let origin = Origin {
            kind,
            path: path.clone(),
            ai_made: self.index.within(kind, &path),
        };
        let trashed = holder.join(self.file_name(kind, path.name()));
        let moved = serde_json::to_string_pretty(&origin)
            .map_err(std::io::Error::other)
            .and_then(|json| std::fs::write(holder.join(ORIGIN_FILE), json))
            .and_then(|()| std::fs::rename(self.file_path(kind, &path), trashed));
        if let Err(error) = moved {
            let _ = std::fs::remove_file(holder.join(ORIGIN_FILE));
            let _ = std::fs::remove_dir(holder);
            return Err(error.into());
        }
        for marked in &origin.ai_made {
            self.index.ai_made.remove(marked);
        }
        self.index.save();
        Ok(TrashEntry { id, kind, path })
    }

    /// What can be restored, the latest first.
    pub fn trash_entries(&self) -> Vec<TrashEntry> {
        let mut entries: Vec<TrashEntry> = std::fs::read_dir(&self.trash_dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let id = entry.ok()?.file_name().into_string().ok()?;
                let origin = self.origin(&id)?;
                Some(TrashEntry {
                    id,
                    kind: origin.kind,
                    path: origin.path,
                })
            })
            .collect();
        entries.sort_by(|a, b| b.id.cmp(&a.id));
        entries
    }

    /// Puts a trashed item back where it was.
    pub fn restore(&mut self, id: &str) -> Result<LibraryPath, LibraryError> {
        let missing = || LibraryError::InvalidName(id.to_owned());
        let entry = self
            .trash_entries()
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(missing)?;
        let origin = self.origin(id).ok_or_else(missing)?;
        self.writable(&entry.path)?;
        let (to, taken) = self.locate(entry.kind, &entry.path);
        if taken {
            return Err(LibraryError::AlreadyExists(to));
        }
        let holder = self.trash_dir.join(id);
        std::fs::create_dir_all(self.file_path(ItemKind::Folder, &to.parent()))?;
        std::fs::rename(
            holder.join(self.file_name(entry.kind, entry.path.name())),
            self.file_path(entry.kind, &to),
        )?;
        for marked in origin.ai_made {
            let marked = marked.rebased(&entry.path, &to).unwrap_or(marked);
            self.index.ai_made.insert(marked);
        }
        self.index.save();
        let _ = std::fs::remove_file(holder.join(ORIGIN_FILE));
        let _ = std::fs::remove_dir(holder);
        Ok(to)
    }

    pub fn is_ai_made(&self, patch: &LibraryPath) -> bool {
        self.index.ai_made.contains(patch)
    }

    /// Remembers that an AI wrote this patch.
    pub fn mark_ai_made(&mut self, patch: &LibraryPath) {
        if self.index.ai_made.insert(patch.clone()) {
            self.index.save();
        }
    }

    /// Forgets that an AI wrote this patch, as when the user replaces it.
    pub fn unmark_ai_made(&mut self, patch: &LibraryPath) {
        if self.index.ai_made.remove(patch) {
            self.index.save();
        }
    }

    fn put(&mut self, patch: &LibraryPath, contents: &str) -> Result<LibraryPath, LibraryError> {
        let (found, exists) = self.locate(ItemKind::Patch, patch);
        let target = if exists {
            if found.name() != patch.name() {
                return Err(LibraryError::AlreadyExists(found));
            }
            found
        } else {
            self.vacant(ItemKind::Patch, patch, None)?
        };
        let file = self.file_path(ItemKind::Patch, &target);
        let folder = self.file_path(ItemKind::Folder, &target.parent());
        std::fs::create_dir_all(&folder)?;
        // Written beside and renamed over, so a crash never truncates a patch.
        let temporary = folder.join(format!(".{}.tmp", target.name()));
        std::fs::write(&temporary, contents)?;
        std::fs::rename(&temporary, file)?;
        // A mark left by a file removed outside the app is not for this one.
        if !exists && self.index.ai_made.remove(&target) {
            self.index.save();
        }
        Ok(target)
    }

    fn writable(&self, path: &LibraryPath) -> Result<(), LibraryError> {
        if self.is_locked(path) {
            Err(LibraryError::ReadOnly(path.clone()))
        } else {
            Ok(())
        }
    }

    /// An existing item the user may change, as the disk spells it.
    fn changeable(&self, kind: ItemKind, path: &LibraryPath) -> Result<LibraryPath, LibraryError> {
        let (found, exists) = self.locate(kind, path);
        if found.is_root() || !exists {
            return Err(LibraryError::NotFound(path.clone()));
        }
        self.writable(&found)?;
        Ok(found)
    }

    /// `path`, ready for a new item: no item but `moving` has its name, and
    /// the names it introduces are good ones. A moved item may keep its name.
    fn vacant(
        &self,
        kind: ItemKind,
        path: &LibraryPath,
        moving: Option<&LibraryPath>,
    ) -> Result<LibraryPath, LibraryError> {
        if path.is_root() {
            return Err(LibraryError::InvalidName(String::new()));
        }
        let mut folder = LibraryPath::root();
        for name in path.parent().segments() {
            let (found, exists) = self.locate(ItemKind::Folder, &folder.join(name)?);
            if !exists {
                check_name(name)?;
            }
            folder = found;
        }
        let target = folder.join(path.name())?;
        let (found, taken) = self.locate(kind, &target);
        if taken && moving != Some(&found) {
            return Err(LibraryError::AlreadyExists(found));
        }
        if moving.is_none_or(|from| from.name() != target.name()) {
            check_name(target.name())?;
        }
        Ok(target)
    }

    /// `path` spelled as what is on disk spells it, and whether it is there.
    /// Names with nothing on disk are kept as given.
    fn locate(&self, kind: ItemKind, path: &LibraryPath) -> (LibraryPath, bool) {
        let mut found = LibraryPath::root();
        let mut exists = true;
        let depth = path.segments().count();
        for (level, name) in path.segments().enumerate() {
            let wanted = if level + 1 == depth {
                kind
            } else {
                ItemKind::Folder
            };
            let on_disk = exists
                .then(|| self.spelling(&found, name, wanted))
                .flatten();
            exists = on_disk.is_some();
            found = found
                .join(on_disk.as_deref().unwrap_or(name))
                .expect("a directory entry and a segment are both single names");
        }
        (found, exists)
    }

    /// The name in `folder` that is `name`, preferring the exact one.
    fn spelling(&self, folder: &LibraryPath, name: &str, kind: ItemKind) -> Option<String> {
        let folded = name.to_lowercase();
        let mut close = None;
        for (entry, entry_kind) in self.entries(folder) {
            if entry_kind != kind {
                continue;
            }
            if entry == name {
                return Some(entry);
            }
            if entry.to_lowercase() == folded {
                close = Some(entry);
            }
        }
        close
    }

    /// The folders and patches directly inside `folder`, hidden ones left out.
    fn entries(&self, folder: &LibraryPath) -> impl Iterator<Item = (String, ItemKind)> {
        std::fs::read_dir(self.file_path(ItemKind::Folder, folder))
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let name = entry.file_name().into_string().ok()?;
                if name.starts_with('.') {
                    return None;
                }
                // Only a link costs another look to see where it leads.
                let kind = entry.file_type().ok()?;
                if kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()) {
                    return Some((name, ItemKind::Folder));
                }
                let stem = name.strip_suffix(self.extension)?.strip_suffix('.')?;
                Some((stem.to_owned(), ItemKind::Patch))
            })
    }

    fn file_name(&self, kind: ItemKind, name: &str) -> String {
        match kind {
            ItemKind::Folder => name.to_owned(),
            ItemKind::Patch => format!("{name}.{}", self.extension),
        }
    }

    /// An empty folder in the trash, named after the time.
    fn new_trash_folder(&self) -> std::io::Result<(String, PathBuf)> {
        std::fs::create_dir_all(&self.trash_dir)?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        let mut attempt = 0_u32;
        loop {
            // Fixed width, so that names sort by time.
            let id = format!("{millis:015}-{attempt:03}");
            let holder = self.trash_dir.join(&id);
            match std::fs::create_dir(&holder) {
                Ok(()) => return Ok((id, holder)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
                Err(error) => return Err(error),
            }
        }
    }

    /// What the trash folder `id` holds, if the item is still there.
    fn origin(&self, id: &str) -> Option<Origin> {
        let holder = self.trash_dir.join(id);
        let json = std::fs::read_to_string(holder.join(ORIGIN_FILE)).ok()?;
        let origin: Origin = serde_json::from_str(&json).ok()?;
        holder
            .join(self.file_name(origin.kind, origin.path.name()))
            .exists()
            .then_some(origin)
    }
}

/// What is needed to restore a trashed item.
#[derive(Serialize, Deserialize)]
struct Origin {
    kind: ItemKind,
    path: LibraryPath,
    #[serde(default)]
    ai_made: BTreeSet<LibraryPath>,
}

/// Reads `library.json`. A damaged one is set aside: losing its marks only
/// takes permissions away from the AI.
fn open_index(path: PathBuf) -> SettingsFile<LibraryIndex> {
    SettingsFile::load(path.clone()).unwrap_or_else(|error| {
        eprintln!("Library index set aside: {error}");
        let _ = std::fs::rename(&path, path.with_extension("json.bad"));
        SettingsFile::new(path, LibraryIndex::default())
    })
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::library::{
        LibraryError, LibraryPath,
        store::{ItemKind, LibraryStore},
    };

    const EXTENSION: &str = "json";

    #[test]
    fn written_patches_are_scanned_and_read_back() {
        let (_root, mut library) = empty();
        library.write(&path("Bass/Sub/Deep v2.5"), "deep").unwrap();
        library.write(&path("Loose"), "loose").unwrap();
        std::fs::write(library.patches_dir.join("notes.txt"), "").unwrap();
        std::fs::write(library.patches_dir.join(".hidden.json"), "").unwrap();

        let found = library.scan();
        assert_eq!(found.folders(), [path("Bass"), path("Bass/Sub")]);
        assert_eq!(found.patches(), [path("Bass/Sub/Deep v2.5"), path("Loose")]);
        assert_eq!(library.read(&path("bass/sub/deep V2.5")).unwrap(), "deep");
        assert!(matches!(
            library.read(&path("Bass/None")),
            Err(LibraryError::NotFound(_))
        ));
    }

    #[test]
    fn names_differing_only_in_case_are_one_name() {
        let (_root, mut library) = empty();
        library.write(&path("Bass/Deep"), "one").unwrap();

        assert!(matches!(
            library.write(&path("Bass/deep"), "two"),
            Err(LibraryError::AlreadyExists(_))
        ));
        assert_eq!(
            library.write(&path("bass/Deep"), "two").unwrap(),
            path("Bass/Deep")
        );
        assert!(matches!(
            library.create_folder(&path("BASS")),
            Err(LibraryError::AlreadyExists(_))
        ));
        assert_eq!(
            library.write(&path("BASS/Other"), "").unwrap(),
            path("Bass/Other")
        );
        // Renaming an item to another spelling of itself is not a clash.
        let renamed = library
            .move_item(ItemKind::Patch, &path("Bass/Deep"), &path("Bass/DEEP"))
            .unwrap();
        assert_eq!(library.scan().resolve("deep"), Ok(&renamed));
        assert_eq!(library.read(&renamed).unwrap(), "two");
    }

    #[test]
    fn unlocked_factory_content_changes_like_the_users_own() {
        let (_root, mut library) = empty();
        let factory = path("Factory/Rev2/Pad");
        library.install_factory(&factory, "pad").unwrap();
        library.set_factory_editable(true);

        library.write(&factory, "tuned").unwrap();
        library.install_factory(&factory, "pad").unwrap();
        assert_eq!(library.read(&factory).unwrap(), "tuned");

        library.trash(ItemKind::Patch, &factory).unwrap();
        library.install_factory(&factory, "pad").unwrap();
        assert!(!library.exists(ItemKind::Patch, &factory));
    }

    #[test]
    fn factory_content_changes_only_by_importing() {
        let (_root, mut library) = empty();
        let factory = path("Factory/Rev2/Pad");
        library.write_factory(&factory, "pad").unwrap();
        library.write(&path("Mine"), "mine").unwrap();

        assert!(read_only(library.write(&factory, "x")));
        assert!(read_only(library.write(&path("factory/New"), "x")));
        assert!(read_only(library.create_folder(&path("Factory/Mine"))));
        assert!(read_only(library.move_item(
            ItemKind::Patch,
            &factory,
            &path("Pad")
        )));
        assert!(read_only(library.move_item(
            ItemKind::Patch,
            &path("Mine"),
            &path("Factory/Mine")
        )));
        assert!(read_only(
            library.duplicate(&path("Mine"), &path("Factory/Copy"))
        ));
        assert!(library.trash(ItemKind::Folder, &path("Factory")).is_err());
        assert!(library.write_factory(&path("Mine"), "x").is_err());

        let copy = library.duplicate(&factory, &path("Pads/Pad")).unwrap();
        assert_eq!(library.read(&copy).unwrap(), "pad");
        assert_eq!(library.read(&factory).unwrap(), "pad");
    }

    #[test]
    fn moving_never_replaces_another_item() {
        let (_root, mut library) = empty();
        library.write(&path("Bass/Deep"), "deep").unwrap();
        library.write(&path("Seq/Deep"), "other").unwrap();

        for (kind, from, to) in [
            (ItemKind::Patch, "Bass/Deep", "Seq/deep"),
            (ItemKind::Folder, "Bass", "seq"),
        ] {
            assert!(matches!(
                library.move_item(kind, &path(from), &path(to)),
                Err(LibraryError::AlreadyExists(_))
            ));
        }
        assert!(matches!(
            library.move_item(ItemKind::Folder, &path("Bass"), &path("bass/Inner")),
            Err(LibraryError::IntoItself(_))
        ));
        assert!(
            library
                .duplicate(&path("Bass/Deep"), &path("Seq/Deep"))
                .is_err()
        );
        assert_eq!(library.read(&path("Seq/Deep")).unwrap(), "other");
    }

    #[test]
    fn marks_follow_their_patches() {
        let (root, mut library) = empty();
        let made = library.write(&path("Ideas/One"), "1").unwrap();
        library.mark_ai_made(&made);

        library
            .move_item(ItemKind::Folder, &path("Ideas"), &path("Kept/Ideas"))
            .unwrap();
        assert!(library.is_ai_made(&path("Kept/Ideas/One")));
        assert!(!library.is_ai_made(&made));

        // They are kept in a file, so they survive a restart.
        let mut library = LibraryStore::open(root.path(), EXTENSION);
        assert!(library.is_ai_made(&path("Kept/Ideas/One")));

        // A file removed outside the app leaves no mark for the next one.
        std::fs::remove_file(root.path().join("patches/Kept/Ideas/One.json")).unwrap();
        library.write(&path("Kept/Ideas/One"), "mine").unwrap();
        assert!(!library.is_ai_made(&path("Kept/Ideas/One")));
    }

    #[test]
    fn trashed_items_come_back_with_their_marks() {
        let (_root, mut library) = empty();
        let made = library.write(&path("Bass/Sub/Deep"), "deep").unwrap();
        library.write(&path("Bass/Lone"), "lone").unwrap();
        library.mark_ai_made(&made);

        let patch = library.trash(ItemKind::Patch, &path("Bass/Lone")).unwrap();
        let folder = library.trash(ItemKind::Folder, &path("Bass")).unwrap();
        assert!(library.scan().patches().is_empty());
        assert!(!library.is_ai_made(&made));
        assert_eq!(library.trash_entries(), [folder.clone(), patch.clone()]);

        assert_eq!(library.restore(&folder.id).unwrap(), path("Bass"));
        assert_eq!(library.restore(&patch.id).unwrap(), path("Bass/Lone"));
        assert!(library.is_ai_made(&made));
        assert_eq!(library.scan().patches().len(), 2);
        assert!(library.trash_entries().is_empty());
        assert!(library.restore(&patch.id).is_err());
    }

    #[test]
    fn restoring_never_replaces_another_item() {
        let (_root, mut library) = empty();
        library.write(&path("Deep"), "old").unwrap();
        let entry = library.trash(ItemKind::Patch, &path("Deep")).unwrap();
        library.write(&path("Deep"), "new").unwrap();

        assert!(matches!(
            library.restore(&entry.id),
            Err(LibraryError::AlreadyExists(_))
        ));
        assert_eq!(library.read(&path("Deep")).unwrap(), "new");
        assert_eq!(library.trash_entries(), [entry]);
    }

    #[test]
    fn new_names_are_checked_but_found_ones_are_kept() {
        let (_root, mut library) = empty();
        for name in ["a:b", "Mine/trailing ", "bad./Patch"] {
            assert!(
                matches!(
                    library.write(&path(name), ""),
                    Err(LibraryError::InvalidName(_))
                ),
                "{name:?}"
            );
        }
        // Put there by hand: still listed, and can be saved again.
        std::fs::write(library.patches_dir.join("trailing .json"), "old").unwrap();
        let found = path("trailing ");
        assert_eq!(library.scan().patches(), std::slice::from_ref(&found));
        library.write(&found, "new").unwrap();
        assert_eq!(library.read(&found).unwrap(), "new");

        let moved = library
            .move_item(ItemKind::Patch, &found, &path("Kept/trailing "))
            .unwrap();
        let entry = library.trash(ItemKind::Patch, &moved).unwrap();
        assert_eq!(library.restore(&entry.id).unwrap(), moved);
        assert_eq!(library.read(&moved).unwrap(), "new");
    }

    fn read_only<T>(result: Result<T, LibraryError>) -> bool {
        matches!(result, Err(LibraryError::ReadOnly(_)))
    }

    fn empty() -> (TempDir, LibraryStore) {
        let root = tempfile::tempdir().unwrap();
        let library = LibraryStore::open(root.path(), EXTENSION);
        (root, library)
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
