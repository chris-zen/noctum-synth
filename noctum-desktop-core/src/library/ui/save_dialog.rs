//! The Save As dialog: a name, a folder of the user's, and new folders.

use eframe::egui;

use crate::library::{
    LibraryError, LibraryPath, Snapshot, check_name,
    ui::breadcrumb::{ROOT_ICON, breadcrumb},
};

const WIDTH: f32 = 420.0;
const FOLDERS_HEIGHT: f32 = 200.0;
const INDENT: f32 = 16.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveDialogAction {
    Cancel,
    /// Write `patch`, over one of that name if `replaces`.
    Save {
        patch: LibraryPath,
        replaces: bool,
    },
    /// The folder chosen, from [`SaveDialog::choose`].
    Pick(LibraryPath),
    /// Answer with [`SaveDialog::folder_created`] or [`SaveDialog::failed`].
    CreateFolder(LibraryPath),
}

pub struct SaveDialog {
    name: String,
    folder: LibraryPath,
    /// The name being typed for a new folder.
    new_folder: Option<String>,
    error: Option<String>,
    focus_name: bool,
    focus_folder: bool,
    /// Set when only a folder is asked for: the title and the button.
    choosing: Option<(&'static str, &'static str)>,
}

impl SaveDialog {
    /// Starts in `folder`, or at the top if that is locked factory content.
    pub fn new(name: &str, folder: LibraryPath) -> Self {
        Self {
            name: name.to_owned(),
            folder,
            new_folder: None,
            error: None,
            focus_name: true,
            focus_folder: false,
            choosing: None,
        }
    }

    /// Asks for a folder alone, starting in `folder`.
    pub fn choose(title: &'static str, button: &'static str, folder: LibraryPath) -> Self {
        Self {
            choosing: Some((title, button)),
            ..Self::new("", folder)
        }
    }

    fn leave_locked(&mut self, snapshot: &Snapshot) {
        if snapshot.is_locked(&self.folder) {
            self.folder = LibraryPath::root();
        }
    }

    pub fn folder_created(&mut self, folder: LibraryPath) {
        self.folder = folder;
        self.new_folder = None;
        self.error = None;
    }

    pub fn failed(&mut self, error: String) {
        self.error = Some(error);
    }

    pub fn show(&mut self, ctx: &egui::Context, snapshot: &Snapshot) -> Option<SaveDialogAction> {
        self.leave_locked(snapshot);
        let mut action = None;
        let modal = egui::Modal::new(egui::Id::new("library_save_dialog")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading(self.choosing.map_or("Save patch", |(title, _)| title));
            ui.horizontal(|ui| {
                if self.choosing.is_some() {
                    return;
                }
                ui.label("Name");
                let field =
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                if std::mem::take(&mut self.focus_name) {
                    field.request_focus();
                }
                if field.changed() {
                    self.error = None;
                }
                if field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    action = self.save_action(snapshot);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Folder");
                if let Some(folder) = breadcrumb(ui, snapshot, &self.folder).clicked
                    && !snapshot.is_locked(&folder)
                {
                    self.folder = folder;
                }
            });
            self.folders(ui, snapshot);
            if let Some(created) = self.new_folder_row(ui) {
                action = Some(created);
            }
            if let Some((_, button)) = self.choosing {
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(button).clicked() {
                        action = Some(SaveDialogAction::Pick(self.folder.clone()));
                    }
                    if ui.button("Cancel").clicked() {
                        action = Some(SaveDialogAction::Cancel);
                    }
                });
                return;
            }
            let target = self.target(snapshot);
            match (&self.error, &target) {
                (Some(error), _) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                (None, Ok((patch, true))) => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("\"{patch}\" exists and will be replaced."),
                    );
                }
                (None, Err(error)) if !self.name.trim().is_empty() => {
                    ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                }
                _ => {
                    ui.label("");
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let replaces = matches!(target, Ok((_, true)));
                let label = if replaces { "Replace" } else { "Save" };
                if ui
                    .add_enabled(target.is_ok(), egui::Button::new(label))
                    .clicked()
                {
                    action = self.save_action(snapshot);
                }
                if ui.button("Cancel").clicked() {
                    action = Some(SaveDialogAction::Cancel);
                }
            });
        });
        if modal.should_close() {
            action = Some(SaveDialogAction::Cancel);
        }
        action
    }

    /// The path to write, spelled as an existing patch of that name is, and
    /// whether there is one.
    fn target(&self, snapshot: &Snapshot) -> Result<(LibraryPath, bool), LibraryError> {
        let name = self.name.trim();
        let path = self.folder.join(name)?;
        let existing = snapshot
            .patches()
            .iter()
            .find(|found| found.as_str().eq_ignore_ascii_case(path.as_str()));
        match existing {
            Some(found) => Ok((found.clone(), true)),
            None => {
                check_name(name)?;
                Ok((path, false))
            }
        }
    }

    fn save_action(&self, snapshot: &Snapshot) -> Option<SaveDialogAction> {
        self.target(snapshot)
            .ok()
            .map(|(patch, replaces)| SaveDialogAction::Save { patch, replaces })
    }

    fn folders(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        egui::ScrollArea::vertical()
            .max_height(FOLDERS_HEIGHT)
            .min_scrolled_height(FOLDERS_HEIGHT)
            .auto_shrink(false)
            .show(ui, |ui| {
                if ui
                    .selectable_label(self.folder.is_root(), ROOT_ICON)
                    .on_hover_text("Library")
                    .clicked()
                {
                    self.folder = LibraryPath::root();
                }
                for folder in snapshot
                    .folders()
                    .iter()
                    .filter(|path| !snapshot.is_locked(path))
                {
                    ui.horizontal(|ui| {
                        ui.add_space(INDENT * folder.segments().count() as f32);
                        if ui
                            .selectable_label(self.folder == *folder, folder.name())
                            .clicked()
                        {
                            self.folder = folder.clone();
                        }
                    });
                }
            });
    }

    /// The button that asks for a new folder's name, then the field for it.
    fn new_folder_row(&mut self, ui: &mut egui::Ui) -> Option<SaveDialogAction> {
        let Some(name) = &mut self.new_folder else {
            if ui.button("+ New folder").clicked() {
                self.new_folder = Some(String::new());
                self.focus_folder = true;
            }
            return None;
        };
        let mut create = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(name).hint_text("Folder name"));
            if std::mem::take(&mut self.focus_folder) {
                field.request_focus();
            }
            create |= field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            create |= ui.button("Create").clicked();
            cancel = ui.button("✖").clicked();
        });
        let path = self.folder.join(name.trim());
        if cancel {
            self.new_folder = None;
        }
        if !create {
            return None;
        }
        match path {
            Ok(path) => Some(SaveDialogAction::CreateFolder(path)),
            Err(error) => {
                self.failed(error.to_string());
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::library::{LibraryPath, Snapshot, ui::save_dialog::SaveDialog};

    #[test]
    fn saving_over_a_patch_uses_its_spelling_and_says_so() {
        let snapshot = Snapshot::new(vec![path("Bass")], vec![path("Bass/Deep")]);
        let target = |name| SaveDialog::new(name, path("Bass")).target(&snapshot);
        assert_eq!(target(" deep ").unwrap(), (path("Bass/Deep"), true));
        assert_eq!(target("Deep 2").unwrap(), (path("Bass/Deep 2"), false));
        for name in ["", "a/b", "a:b", "end."] {
            assert!(target(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn it_never_starts_in_factory_content() {
        let snapshot = Snapshot::new(Vec::new(), Vec::new());
        let mut dialog = SaveDialog::new("Pad", path("Factory/Rev2"));
        dialog.leave_locked(&snapshot);
        assert!(dialog.folder.is_root());
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
