//! The patch library for the MCP tools: what they may write, and what they answer.
//!
//! An AI writes new patches freely. What it did not make itself, it only replaces,
//! moves or renames when the user allows it in Settings, and never deletes; factory
//! patches are read-only.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::{
    library::{
        ItemKind, LibraryPath, ResolveError, Snapshot,
        ui::{Change, Item},
    },
    patches::{PatchFormat, store::PatchStore},
};

/// Most patch names one `list_patches` reply carries.
const PATCH_LIST_LIMIT: usize = 200;

/// One instrument's library, as a tool sees it for one call.
pub struct LibraryTools<'a, F: PatchFormat> {
    pub store: &'a mut PatchStore<F>,
    /// Patch files written over MCP this session; they may be saved again freely.
    pub created: &'a mut BTreeSet<String>,
    /// What was moved or trashed, for the app to follow.
    pub changes: &'a mut Vec<Change>,
    /// Whether the user lets an AI replace and move patches it did not make.
    pub allow_overwrite: bool,
}

impl<F: PatchFormat> LibraryTools<'_, F> {
    /// The same library, for a call within the call.
    pub fn reborrow(&mut self) -> LibraryTools<'_, F> {
        LibraryTools {
            store: self.store,
            created: self.created,
            changes: self.changes,
            allow_overwrite: self.allow_overwrite,
        }
    }

    /// The patches in `folder`, the top one without it, whose path contains `filter`.
    pub fn list(
        &mut self,
        filter: Option<&str>,
        folder: Option<&str>,
        recursive: bool,
    ) -> Result<Value, String> {
        self.store.refresh();
        let needle = filter.map(str::to_ascii_lowercase).unwrap_or_default();
        let snapshot = self.store.snapshot();
        let folder = match folder {
            Some(name) => find_folder(&snapshot, name)?,
            None => LibraryPath::root(),
        };
        let listed = |parent: LibraryPath| {
            if recursive {
                parent.is_within(&folder)
            } else {
                parent == folder
            }
        };
        let matching: Vec<&LibraryPath> = snapshot
            .patches()
            .iter()
            .filter(|path| listed(path.parent()))
            .filter(|path| path.as_str().to_ascii_lowercase().contains(&needle))
            .collect();
        let folders: Vec<Value> = snapshot
            .folders()
            .iter()
            .filter(|path| !path.is_root() && listed(path.parent()))
            .map(|path| json!({ "path": path, "patches": snapshot.patch_count(path) }))
            .collect();
        let user = matching.iter().filter(|path| !path.is_factory()).count();
        Ok(json!({
            "folders": folders,
            "total": matching.len(),
            "user_patches": user,
            "factory_patches": matching.len() - user,
            "truncated": matching.len() > PATCH_LIST_LIMIT,
            "names": matching.into_iter().take(PATCH_LIST_LIMIT).collect::<Vec<_>>(),
            "loaded": self.store.loaded_name(),
        }))
    }

    /// The patch `name` means, with its path. It does not become the loaded one.
    pub fn read(&mut self, name: &str) -> Result<(String, F::Patch), String> {
        self.store.refresh();
        let path = resolve_name(self.store, name)?;
        let patch = self.store.load_patch(&path)?;
        Ok((path, patch))
    }

    /// Where a save under `name` goes, or why it may not be saved there.
    pub fn save_target(&mut self, name: &str, overwrite: bool) -> Result<LibraryPath, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Patch name must not be empty".into());
        }
        self.store.refresh();
        let path = named_path(self.store, trimmed)?;
        if self.store.library.is_locked(&path) {
            return Err(format!(
                "\"{path}\" is factory content, which is read-only; choose a name such as U01-Name"
            ));
        }
        let existing = self.store.existing(&path).cloned();
        if let Some(found) = &existing
            && !self.created.contains(found.as_str())
        {
            if !overwrite {
                return Err(format!(
                    "A patch named \"{found}\" already exists; pass overwrite: true to replace it, or pick another name"
                ));
            }
            if !self.allow_overwrite {
                return Err(format!(
                    "Replacing the existing patch \"{found}\" needs \"Allow the AI to overwrite existing patches\" in the app's Settings > MCP server; ask the user, or save under another name"
                ));
            }
        }
        Ok(existing.unwrap_or(path))
    }

    /// Saves the live patch at a [`Self::save_target`]; it becomes the loaded one.
    pub fn save(&mut self, target: &LibraryPath, patch: &F::Patch) -> Result<(), String> {
        let existed = self.store.existing(target).is_some();
        let written = self
            .store
            .save(target, patch)
            .map_err(|error| format!("Could not save \"{target}\": {error}"))?;
        self.wrote(&written, existed);
        Ok(())
    }

    /// Writes a patch to a [`Self::save_target`], and leaves the loaded one as it is.
    pub fn write(&mut self, target: &LibraryPath, patch: &F::Patch) -> Result<LibraryPath, String> {
        let existed = self.store.existing(target).is_some();
        let written = self
            .store
            .write_patch(target, patch)
            .map_err(|error| format!("Could not save \"{target}\": {error}"))?;
        self.wrote(&written, existed);
        Ok(written)
    }

    pub fn create_folder(&mut self, path: &str) -> Result<Value, String> {
        self.store.refresh();
        let trimmed = path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Err("Folder path must not be empty".into());
        }
        let path = new_path::<F>(&self.store.snapshot(), trimmed)?;
        let created = self
            .store
            .create_folder(&path)
            .map_err(|error| error.to_string())?;
        Ok(json!({ "folder": created }))
    }

    /// Moves or renames a patch or a folder. `to` with a '/' at its end is the
    /// folder to move it into.
    pub fn move_item(&mut self, from: &str, to: &str) -> Result<Value, String> {
        self.store.refresh();
        let snapshot = self.store.snapshot();
        let item = find_item(self.store, from)?;
        if self.store.library.is_locked(&item.path) {
            return Err(format!(
                "\"{}\" is factory content, which is read-only",
                item.path
            ));
        }
        if !self.allow_overwrite && !made_by_ai(self.store, &snapshot, &item) {
            return Err(format!(
                "Moving or renaming \"{}\", which holds what an AI did not create, needs \"Allow the AI to overwrite existing patches\" in the app's Settings > MCP server; ask the user",
                item.path
            ));
        }
        let to = to.trim();
        let destination = match to.strip_suffix('/') {
            Some(folder) => folder_path(&snapshot, folder)?
                .join(item.path.name())
                .map_err(|error| error.to_string())?,
            None => new_path::<F>(&snapshot, to)?,
        };
        let destination = self
            .store
            .library
            .move_item(item.kind, &item.path, &destination)
            .map_err(|error| error.to_string())?;
        let reply = json!({ "moved": item.path, "to": destination });
        self.follow(Change::Moved {
            item,
            to: destination,
        });
        Ok(reply)
    }

    /// Moves a patch an AI made to the trash.
    pub fn delete(&mut self, name: &str) -> Result<Value, String> {
        self.store.refresh();
        let name = resolve_name(self.store, name)?;
        let path = LibraryPath::parse(&name).map_err(|error| error.to_string())?;
        if !self.store.library.is_ai_made(&path) {
            return Err(format!(
                "\"{path}\" was not created by an AI, so only the user can delete it, in the app's patch browser"
            ));
        }
        self.store
            .library
            .trash(ItemKind::Patch, &path)
            .map_err(|error| error.to_string())?;
        let reply = json!({
            "deleted": path,
            "note": "It is in the trash, from which the user can restore it in the app.",
        });
        self.follow(Change::Trashed(Item::patch(path)));
        Ok(reply)
    }

    fn wrote(&mut self, written: &LibraryPath, existed: bool) {
        self.created.insert(written.to_string());
        if !existed {
            // Only what the AI made is for the app to delete, not what it replaced.
            self.store.mark_ai_created(written);
        }
    }

    /// Takes in a moved or trashed item.
    fn follow(&mut self, change: Change) {
        self.store.follow(&change);
        *self.created = std::mem::take(self.created)
            .into_iter()
            .filter_map(|name| {
                let path = LibraryPath::parse(&name).ok()?;
                change
                    .follow(&Item::patch(path))
                    .map(|path| path.to_string())
            })
            .collect();
        self.store.refresh();
        self.changes.push(change);
    }
}

/// The library path `name` means for a save: `Folder/Name`, or a bare name,
/// which is the loaded patch when it is that one's and else sits at the top.
/// Names that cannot be file names are refused.
fn named_path<F: PatchFormat>(store: &PatchStore<F>, name: &str) -> Result<LibraryPath, String> {
    if let Some(loaded) = store.loaded_path()
        && loaded.name() == name
    {
        // A factory one is returned as it is, to be refused.
        return Ok(loaded);
    }
    let as_given = LibraryPath::parse(name).ok();
    if let Some(found) = as_given.and_then(|path| store.existing(&path).cloned()) {
        return Ok(found);
    }
    new_path::<F>(&store.snapshot(), name)
}

/// The path for something new, in the folder [`folder_path`] gives.
fn new_path<F: PatchFormat>(snapshot: &Snapshot, name: &str) -> Result<LibraryPath, String> {
    let (folder, leaf) = name.rsplit_once('/').unwrap_or(("", name));
    folder_path(snapshot, folder)?
        .join(without_extension::<F>(leaf))
        .map_err(|error| error.to_string())
}

/// `name` without the extension of a patch file, which a client may write.
fn without_extension<F: PatchFormat>(name: &str) -> &str {
    let name = name.trim();
    name.strip_suffix(F::EXTENSION)
        .and_then(|name| name.strip_suffix('.'))
        .unwrap_or(name)
}

/// The folder `name` means, taking those that exist as they are spelled.
fn folder_path(snapshot: &Snapshot, name: &str) -> Result<LibraryPath, String> {
    name.split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .try_fold(LibraryPath::root(), |folder, segment| {
            let existing = snapshot
                .folders()
                .iter()
                .find(|path| path.parent() == folder && path.name().eq_ignore_ascii_case(segment));
            match existing {
                Some(path) => Ok(path.clone()),
                None => folder.join(segment),
            }
        })
        .map_err(|error| error.to_string())
}

/// Finds a folder by its path, ignoring case; "" is the top one.
fn find_folder(snapshot: &Snapshot, name: &str) -> Result<LibraryPath, String> {
    let wanted = name.trim().trim_matches('/');
    if wanted.is_empty() {
        return Ok(LibraryPath::root());
    }
    let folders = snapshot.folders();
    folders
        .iter()
        .find(|path| path.as_str() == wanted)
        .or_else(|| {
            folders
                .iter()
                .find(|path| path.as_str().eq_ignore_ascii_case(wanted))
        })
        .cloned()
        .ok_or_else(|| format!("No folder {wanted:?}; list_patches gives the folders"))
}

/// The patch at `name`, else the folder there, else the only patch of that name.
/// A trailing '/' means the folder.
fn find_item<F: PatchFormat>(store: &PatchStore<F>, name: &str) -> Result<Item, String> {
    let trimmed = name.trim();
    let folder_only = trimmed.ends_with('/');
    let patch = store.resolve(trimmed).ok();
    if !folder_only
        && let Some(path) = &patch
        && path.as_str().eq_ignore_ascii_case(trimmed)
    {
        return Ok(Item::patch(path.clone()));
    }
    let folder = find_folder(&store.snapshot(), trimmed);
    match folder {
        Ok(folder) if !folder.is_root() => Ok(Item::folder(folder)),
        _ if folder_only => Err(format!("No folder {trimmed:?}")),
        _ => {
            let name = resolve_name(store, trimmed)?;
            LibraryPath::parse(&name)
                .map(Item::patch)
                .map_err(|error| error.to_string())
        }
    }
}

/// Whether `item` is an AI's to move: a patch it created, or a folder holding
/// no other patches.
fn made_by_ai<F: PatchFormat>(store: &PatchStore<F>, snapshot: &Snapshot, item: &Item) -> bool {
    match item.kind {
        ItemKind::Patch => store.library.is_ai_made(&item.path),
        ItemKind::Folder => snapshot
            .patches()
            .iter()
            .filter(|path| path.parent().is_within(&item.path))
            .all(|path| store.library.is_ai_made(path)),
    }
}

/// Finds a stored patch by its path or unambiguous name, ignoring case.
fn resolve_name<F: PatchFormat>(store: &PatchStore<F>, name: &str) -> Result<String, String> {
    let trimmed = without_extension::<F>(name);
    store
        .resolve(trimmed)
        .map(|path| path.to_string())
        .map_err(|error| match error {
            ResolveError::Ambiguous(paths) => format!(
                "Several patches are named {trimmed:?}; give the path: {}",
                quoted(&paths)
            ),
            ResolveError::NotFound { similar } if similar.is_empty() => {
                format!("No patch named {trimmed:?}; use list_patches to see what is stored")
            }
            ResolveError::NotFound { similar } => format!(
                "No patch named {trimmed:?}; similar names: {}",
                quoted(&similar)
            ),
        })
}

fn quoted(paths: &[LibraryPath]) -> String {
    let names: Vec<&str> = paths.iter().map(LibraryPath::as_str).collect();
    format!("{names:?}")
}

#[cfg(test)]
mod tests {
    use crate::{mcp::library::without_extension, patches::test_patches::TestPatches};

    #[test]
    fn a_name_loses_the_extension_of_its_own_format_only() {
        let stem = without_extension::<TestPatches>;
        assert_eq!(stem(" Bells/One.test "), "Bells/One");
        assert_eq!(stem("One.json"), "One.json");
        assert_eq!(stem("Contest"), "Contest");
        assert_eq!(stem("One"), "One");
    }
}
