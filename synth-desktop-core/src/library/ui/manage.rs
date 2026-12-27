//! Carries out [`Command`]s on the library, asking first where it should, and
//! says what moved so that the app can follow.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use eframe::egui;

use crate::library::{
    ItemKind, LibraryError, LibraryPath, LibraryStore, Snapshot,
    ui::{
        browser::Browser,
        command::{Command, Item},
        save_dialog::{SaveDialog, SaveDialogAction},
    },
};

const NEW_FOLDER_NAME: &str = "New folder";
const NOTICE_TIME: Duration = Duration::from_secs(10);

/// Something that happened to an item of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Moved { item: Item, to: LibraryPath },
    Trashed(Item),
}

impl Change {
    /// Where `subject` is now; `None` once it is in the trash.
    pub fn follow(&self, subject: &Item) -> Option<LibraryPath> {
        let (item, to) = match self {
            Self::Moved { item, to } => (item, Some(to)),
            Self::Trashed(item) => (item, None),
        };
        let it = item == subject;
        // A patch may share its path with a folder, and is not inside it.
        let inside = item.kind == ItemKind::Folder
            && subject.path != item.path
            && subject.path.is_within(&item.path);
        if !it && !inside {
            return Some(subject.path.clone());
        }
        to.and_then(|to| subject.path.rebased(&item.path, to))
    }
}

#[derive(Default)]
pub struct Manager {
    dialog: Option<Dialog>,
    notice: Option<Notice>,
    failure: Option<String>,
}

impl Manager {
    /// Whether a dialog has the keyboard.
    pub fn is_asking(&self) -> bool {
        self.dialog.is_some()
    }

    /// Why something last did not work, once. Ask after [`Self::run`] and
    /// [`Self::show`], and put it where the user looks.
    pub fn take_failure(&mut self) -> Option<String> {
        self.failure.take()
    }

    /// Returns `Some` if the library changed, with what moved: scan it again.
    pub fn run(
        &mut self,
        command: Command,
        library: &mut LibraryStore,
        browser: &mut Browser,
    ) -> Option<Vec<Change>> {
        let mut changes = Vec::new();
        match command {
            Command::Rename { item, name } => match item.path.parent().join(&name) {
                Ok(to) => self.move_item(library, item, &to, &mut changes),
                Err(error) => {
                    self.failure = Some(library.failure("rename", item.kind, &item.path, &error));
                }
            },
            Command::Move { items, to } => self.move_into(library, items, &to, &mut changes),
            Command::ChooseDestination(items) => {
                let start = items.first().map(|item| item.path.parent());
                let picker = SaveDialog::choose("Move to", "Move", start.unwrap_or_default());
                self.dialog = Some(Dialog::Move { items, picker });
                return None;
            }
            Command::Duplicate(patches) => {
                for patch in patches {
                    self.copy_into(library, &patch, &patch.parent());
                }
            }
            Command::ChooseCopy(patches) => {
                let picker = SaveDialog::choose("Duplicate to", "Duplicate", LibraryPath::root());
                self.dialog = Some(Dialog::Copy { patches, picker });
                return None;
            }
            Command::NewFolder(parent) => {
                match free_path(library, ItemKind::Folder, &parent, NEW_FOLDER_NAME)
                    .and_then(|path| library.create_folder(&path))
                {
                    Ok(created) => {
                        browser.open_folder(parent);
                        browser.start_rename(Item::folder(created));
                    }
                    Err(error) => {
                        let action = "make a folder in";
                        self.failure =
                            Some(library.failure(action, ItemKind::Folder, &parent, &error));
                    }
                }
            }
            Command::Trash(items) => {
                self.dialog = Some(Dialog::Trash(items));
                return None;
            }
            Command::Restore(id) => {
                // "Undo" goes once it has all been restored by hand.
                self.notice.take_if(|notice| {
                    let offered = notice.undo.contains(&id);
                    notice.undo.retain(|other| *other != id);
                    offered && notice.undo.is_empty()
                });
                self.restore(library, &id);
            }
            Command::Reveal(item) => {
                let path = library.file_path(item.kind, &item.path);
                if reveal(&path).is_err() {
                    self.failure = Some(format!(
                        "Could not show {}: the file manager did not start",
                        path.display()
                    ));
                }
                return None;
            }
        }
        Some(changes)
    }

    /// The open dialog and the latest notice. Returns as [`Self::run`] does.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        library: &mut LibraryStore,
        snapshot: &Snapshot,
    ) -> Option<Vec<Change>> {
        let changes = self.show_dialog(ctx, library, snapshot);
        self.show_notice(ctx, library).or(changes)
    }

    fn show_dialog(
        &mut self,
        ctx: &egui::Context,
        library: &mut LibraryStore,
        snapshot: &Snapshot,
    ) -> Option<Vec<Change>> {
        let mut changes = Vec::new();
        match self.dialog.take()? {
            Dialog::Move { items, mut picker } => match picker.show(ctx, snapshot) {
                Some(SaveDialogAction::Pick(folder)) => {
                    self.move_into(library, items, &folder, &mut changes);
                }
                answer => {
                    let (open, created) = keep_picking(&mut picker, answer, library);
                    self.dialog = open.then_some(Dialog::Move { items, picker });
                    return created.then_some(changes);
                }
            },
            Dialog::Copy {
                patches,
                mut picker,
            } => match picker.show(ctx, snapshot) {
                Some(SaveDialogAction::Pick(folder)) => {
                    for patch in patches {
                        self.copy_into(library, &patch, &folder);
                    }
                }
                answer => {
                    let (open, created) = keep_picking(&mut picker, answer, library);
                    self.dialog = open.then_some(Dialog::Copy { patches, picker });
                    return created.then_some(changes);
                }
            },
            Dialog::Trash(items) => match confirm_trash(ctx, &items, snapshot) {
                None => {
                    self.dialog = Some(Dialog::Trash(items));
                    return None;
                }
                Some(false) => return None,
                Some(true) => self.trash(library, items, snapshot, &mut changes),
            },
        }
        Some(changes)
    }

    fn show_notice(
        &mut self,
        ctx: &egui::Context,
        library: &mut LibraryStore,
    ) -> Option<Vec<Change>> {
        let notice = self.notice.as_ref()?;
        let left = notice.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.notice = None;
            return None;
        }
        ctx.request_repaint_after(left);
        let mut undo = false;
        let mut dismiss = false;
        egui::Area::new(egui::Id::new("library_notice"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -36.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(&notice.text);
                        undo = !notice.undo.is_empty() && ui.button("Undo").clicked();
                        dismiss = ui.button("✖").clicked();
                    });
                });
            });
        if !undo && !dismiss {
            return None;
        }
        let ids = self.notice.take()?.undo;
        if !undo {
            return None;
        }
        for id in ids {
            self.restore(library, &id);
        }
        Some(Vec::new())
    }

    fn move_into(
        &mut self,
        library: &mut LibraryStore,
        items: Vec<Item>,
        folder: &LibraryPath,
        changes: &mut Vec<Change>,
    ) {
        for item in items {
            match folder.join(item.path.name()) {
                Ok(to) => self.move_item(library, item, &to, changes),
                Err(error) => {
                    self.failure = Some(library.failure("move", item.kind, &item.path, &error));
                }
            }
        }
    }

    fn move_item(
        &mut self,
        library: &mut LibraryStore,
        item: Item,
        to: &LibraryPath,
        changes: &mut Vec<Change>,
    ) {
        match library.move_item(item.kind, &item.path, to) {
            Ok(to) if to != item.path => changes.push(Change::Moved { item, to }),
            Ok(_) => {}
            Err(error) => {
                let renaming = to.parent() == item.path.parent();
                let action = if renaming { "rename" } else { "move" };
                self.failure = Some(library.failure(action, item.kind, &item.path, &error));
            }
        }
    }

    /// Copies a patch into `folder`, numbering it if the name is taken.
    fn copy_into(&mut self, library: &mut LibraryStore, patch: &LibraryPath, folder: &LibraryPath) {
        let copied = free_path(library, ItemKind::Patch, folder, patch.name())
            .and_then(|to| library.duplicate(patch, &to));
        if let Err(error) = copied {
            self.failure = Some(library.failure("copy", ItemKind::Patch, patch, &error));
        }
    }

    fn trash(
        &mut self,
        library: &mut LibraryStore,
        items: Vec<Item>,
        snapshot: &Snapshot,
        changes: &mut Vec<Change>,
    ) {
        let count = patches_within(&items, snapshot);
        let mut undo = Vec::new();
        for item in items {
            match library.trash(item.kind, &item.path) {
                Ok(entry) => {
                    undo.push(entry.id);
                    changes.push(Change::Trashed(item));
                }
                Err(error) => {
                    self.failure = Some(library.failure("trash", item.kind, &item.path, &error));
                }
            }
        }
        if !undo.is_empty() {
            self.notice = Some(Notice {
                text: format!("Moved {} to the trash.", plural(count, "patch", "patches")),
                undo,
                until: Instant::now() + NOTICE_TIME,
            });
        }
    }

    fn restore(&mut self, library: &mut LibraryStore, id: &str) {
        let Err(error) = library.restore(id) else {
            return;
        };
        let entry = library
            .trash_entries()
            .into_iter()
            .find(|entry| entry.id == id);
        self.failure = Some(match entry {
            Some(entry) => library.failure("restore", entry.kind, &entry.path, &error),
            None => format!("Could not restore from the trash: {error}"),
        });
    }
}

enum Dialog {
    Move {
        items: Vec<Item>,
        picker: SaveDialog,
    },
    Copy {
        patches: Vec<LibraryPath>,
        picker: SaveDialog,
    },
    Trash(Vec<Item>),
}

/// A line at the bottom of the window.
struct Notice {
    text: String,
    /// Trash entries that "Undo" restores.
    undo: Vec<String>,
    until: Instant,
}

/// What a folder picker's other answers mean: whether it stays open, and
/// whether a folder was made.
fn keep_picking(
    picker: &mut SaveDialog,
    answer: Option<SaveDialogAction>,
    library: &mut LibraryStore,
) -> (bool, bool) {
    match answer {
        Some(SaveDialogAction::Cancel) => (false, false),
        Some(SaveDialogAction::CreateFolder(folder)) => match library.create_folder(&folder) {
            Ok(created) => {
                picker.folder_created(created);
                (true, true)
            }
            Err(error) => {
                picker.failed(error.to_string());
                (true, false)
            }
        },
        _ => (true, false),
    }
}

/// `Some(true)` to go ahead, `Some(false)` to give up.
fn confirm_trash(ctx: &egui::Context, items: &[Item], snapshot: &Snapshot) -> Option<bool> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::new("library_trash_dialog")).show(ctx, |ui| {
        ui.label(trash_question(items, snapshot));
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Move to trash").clicked() {
                answer = Some(true);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(false);
            }
        });
    });
    if modal.should_close() {
        answer = Some(false);
    }
    answer
}

fn trash_question(items: &[Item], snapshot: &Snapshot) -> String {
    match items {
        [item] if item.kind == ItemKind::Patch => format!("Move \"{}\" to the trash?", item.path),
        [item] => format!(
            "Move \"{}\" and its {} to the trash?",
            item.path,
            plural(patches_within(items, snapshot), "patch", "patches")
        ),
        items => format!("Move {} items to the trash?", items.len()),
    }
}

/// The patches among `items` and inside their folders.
fn patches_within(items: &[Item], snapshot: &Snapshot) -> usize {
    items
        .iter()
        .map(|item| match item.kind {
            ItemKind::Patch => 1,
            ItemKind::Folder => snapshot.patch_count(&item.path),
        })
        .sum()
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// `name` in `folder`, or `name 2`, `name 3` and so on if it is taken.
fn free_path(
    library: &LibraryStore,
    kind: ItemKind,
    folder: &LibraryPath,
    name: &str,
) -> Result<LibraryPath, LibraryError> {
    let mut path = folder.join(name)?;
    let mut number = 1;
    while library.exists(kind, &path) {
        number += 1;
        path = folder.join(&format!("{name} {number}"))?;
    }
    Ok(path)
}

/// Shows a file or folder in the system's file manager.
fn reveal(path: &Path) -> std::io::Result<()> {
    let mut command;
    if cfg!(target_os = "macos") {
        command = std::process::Command::new("open");
        command.arg("-R").arg(path);
    } else if cfg!(windows) {
        command = std::process::Command::new("explorer");
        command.arg("/select,").arg(path);
    } else {
        command = std::process::Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
    }
    let mut shown = command.spawn()?;
    // Waited for elsewhere, so that the window does not stall.
    std::thread::spawn(move || shown.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::library::{
        ItemKind, LibraryPath, LibraryStore,
        ui::{
            browser::Browser,
            command::{Command, Item},
            manage::{Change, Manager, free_path},
        },
    };

    #[test]
    fn what_is_inside_a_moved_folder_follows_it() {
        let moved = Change::Moved {
            item: Item::folder(path("Bass")),
            to: path("Low"),
        };
        let follow = |item| moved.follow(&item);
        assert_eq!(
            follow(Item::patch(path("Bass/Deep"))),
            Some(path("Low/Deep"))
        );
        assert_eq!(follow(Item::patch(path("Bass"))), Some(path("Bass")));
        assert_eq!(follow(Item::folder(path("Bass"))), Some(path("Low")));
        assert_eq!(follow(Item::patch(path("Seq/A"))), Some(path("Seq/A")));
        let trashed = Change::Trashed(Item::patch(path("Seq/A")));
        assert_eq!(trashed.follow(&Item::patch(path("Seq/A"))), None);
    }

    #[test]
    fn commands_move_copy_and_rename_without_replacing() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = LibraryStore::open(dir.path(), "json");
        let mut browser = Browser::default();
        let mut manager = Manager::default();
        for patch in ["Deep", "Bass/Deep"] {
            library.write(&path(patch), "{}").unwrap();
        }
        let mut run = |manager: &mut Manager, library: &mut LibraryStore, command| {
            manager.run(command, library, &mut browser).unwrap()
        };

        // The name is taken, so nothing moves.
        let refused = run(
            &mut manager,
            &mut library,
            Command::Move {
                items: vec![Item::patch(path("Deep"))],
                to: path("Bass"),
            },
        );
        assert!(refused.is_empty());
        let told = manager.take_failure().unwrap();
        assert!(told.starts_with("Could not move "), "{told}");
        assert!(told.ends_with("\"Bass/Deep\" already exists"), "{told}");

        run(
            &mut manager,
            &mut library,
            Command::Duplicate(vec![path("Deep")]),
        );
        assert!(library.exists(ItemKind::Patch, &path("Deep 2")));

        let renamed = run(
            &mut manager,
            &mut library,
            Command::Rename {
                item: Item::folder(path("Bass")),
                name: "Low".into(),
            },
        );
        assert_eq!(renamed.len(), 1);
        assert!(library.exists(ItemKind::Patch, &path("Low/Deep")));

        run(&mut manager, &mut library, Command::NewFolder(path("Low")));
        run(&mut manager, &mut library, Command::NewFolder(path("Low")));
        assert!(library.exists(ItemKind::Folder, &path("Low/New folder 2")));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = LibraryStore::open(dir.path(), "json");
        let free = |library: &LibraryStore| {
            free_path(library, ItemKind::Patch, &LibraryPath::root(), "Pad").unwrap()
        };
        assert_eq!(free(&library), path("Pad"));
        library.write(&path("Pad"), "{}").unwrap();
        assert_eq!(free(&library), path("Pad 2"));
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
