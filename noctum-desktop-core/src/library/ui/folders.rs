//! The column of folders, with the trash at the bottom of the top one.

use eframe::egui;

use crate::library::{
    LibraryPath, Snapshot,
    ui::{
        command::{Command, Dragged, Item},
        menu::{MenuChoice, folder_menu},
        rename::Renaming,
    },
};

const COUNT_WIDTH: f32 = 36.0;
pub(crate) const ROW_PADDING: f32 = 6.0;

pub(crate) enum FolderEvent {
    Open(LibraryPath),
    OpenTrash,
    Rename(Item),
    Ask(Command),
}

pub(crate) struct FolderColumn<'a> {
    pub snapshot: &'a Snapshot,
    pub current: &'a LibraryPath,
    pub in_trash: bool,
    pub renaming: &'a mut Option<Renaming>,
}

impl FolderColumn<'_> {
    pub fn show(&mut self, ui: &mut egui::Ui, width: f32, height: f32) -> Option<FolderEvent> {
        let mut event = None;
        ui.allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .id_salt("library_folders")
                    .max_height(height)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for folder in shown_folders(self.snapshot, self.current) {
                            self.folder_row(ui, folder, &mut event);
                        }
                        self.extra_rows(ui, &mut event);
                    });
            },
        );
        event
    }

    fn folder_row(
        &mut self,
        ui: &mut egui::Ui,
        folder: &LibraryPath,
        event: &mut Option<FolderEvent>,
    ) {
        let (rect, response) = row(ui, egui::Sense::click_and_drag());
        let item = Item::folder(folder.clone());
        if let Some(renaming) = self.renaming.as_mut().filter(|found| found.item == item) {
            if let Some(command) = renaming.show(ui, rect) {
                *self.renaming = None;
                *event = command.map(FolderEvent::Ask);
            }
            return;
        }
        let selected = !self.in_trash && folder == self.current;
        let count = self.snapshot.patch_count(folder).to_string();
        paint_row(ui, rect, &response, selected, folder.name(), Some(&count));
        if response.clicked() {
            *event = Some(FolderEvent::Open(folder.clone()));
        }
        if !self.snapshot.is_locked(folder) {
            if response.drag_started() {
                response.dnd_set_drag_payload(Dragged(vec![item]));
            }
            if let Some(dropped) = drop_target(ui, rect, &response) {
                *event = Some(FolderEvent::Ask(Command::Move {
                    items: dropped.0.clone(),
                    to: folder.clone(),
                }));
            }
        }
        response.context_menu(|ui| match folder_menu(ui, self.snapshot, folder) {
            Some(MenuChoice::Rename(item)) => *event = Some(FolderEvent::Rename(item)),
            Some(MenuChoice::Ask(command)) => *event = Some(FolderEvent::Ask(command)),
            Some(MenuChoice::Load) | None => {}
        });
    }

    /// "New folder" where one can be made, and the trash at the top.
    fn extra_rows(&self, ui: &mut egui::Ui, event: &mut Option<FolderEvent>) {
        if !self.in_trash && !self.snapshot.is_locked(self.current) {
            let (rect, response) = row(ui, egui::Sense::click());
            paint_row(ui, rect, &response, false, "+ New folder", None);
            if response.clicked() {
                *event = Some(FolderEvent::Ask(Command::NewFolder(self.current.clone())));
            }
        }
        if self.in_trash || self.current.is_root() {
            let (rect, response) = row(ui, egui::Sense::click());
            let count = self.snapshot.trash().len().to_string();
            paint_row(ui, rect, &response, self.in_trash, "🗑 Trash", Some(&count));
            if response.clicked() {
                *event = Some(FolderEvent::OpenTrash);
            }
        }
    }
}

/// The folders inside `folder`; for one without any, it and its siblings.
fn shown_folders<'a>(snapshot: &'a Snapshot, folder: &LibraryPath) -> Vec<&'a LibraryPath> {
    let inside = |parent: &LibraryPath| {
        snapshot
            .folders()
            .iter()
            .filter(|path| path.parent() == *parent)
            .collect::<Vec<_>>()
    };
    let children = inside(folder);
    if children.is_empty() && !folder.is_root() {
        inside(&folder.parent())
    } else {
        children
    }
}

fn row(ui: &mut egui::Ui, sense: egui::Sense) -> (egui::Rect, egui::Response) {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_exact_size(size, sense)
}

/// Outlines `rect` while something is dragged over it; returns what is dropped.
pub(crate) fn drop_target(
    ui: &egui::Ui,
    rect: egui::Rect,
    response: &egui::Response,
) -> Option<std::sync::Arc<Dragged>> {
    if response.dnd_hover_payload::<Dragged>().is_some() {
        ui.painter().rect_stroke(
            rect,
            2.0,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Inside,
        );
    }
    response.dnd_release_payload::<Dragged>()
}

pub(crate) fn paint_row(
    ui: &egui::Ui,
    rect: egui::Rect,
    response: &egui::Response,
    selected: bool,
    text: &str,
    trailing: Option<&str>,
) {
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, text)
    });
    let visuals = ui.visuals();
    if selected {
        ui.painter()
            .rect_filled(rect, 2.0, visuals.selection.bg_fill);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, 2.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let color = if selected {
        visuals.selection.stroke.color
    } else {
        visuals.text_color()
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut text_area = rect.shrink2(egui::vec2(ROW_PADDING, 0.0));
    if let Some(trailing) = trailing {
        ui.painter().text(
            text_area.right_center(),
            egui::Align2::RIGHT_CENTER,
            trailing,
            font.clone(),
            visuals.weak_text_color(),
        );
        text_area.max.x -= COUNT_WIDTH;
    }
    ui.painter().with_clip_rect(text_area).text(
        text_area.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        color,
    );
}

#[cfg(test)]
mod tests {
    use crate::library::{LibraryPath, Snapshot, ui::folders::shown_folders};

    #[test]
    fn a_folder_without_folders_shows_its_siblings() {
        let snapshot = Snapshot::new(["Bass", "Bass/Sub", "Seq"].map(path).to_vec(), Vec::new());
        let names = |folder: &str| {
            shown_folders(&snapshot, &path(folder))
                .into_iter()
                .map(LibraryPath::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(""), ["Bass", "Seq"]);
        assert_eq!(names("Bass"), ["Bass/Sub"]);
        assert_eq!(names("Seq"), ["Bass", "Seq"]);
    }

    fn path(text: &str) -> LibraryPath {
        LibraryPath::parse(text).unwrap()
    }
}
