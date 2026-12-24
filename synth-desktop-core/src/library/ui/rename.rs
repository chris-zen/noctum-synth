//! The field that renames a patch or folder where it is listed.

use eframe::egui;

use crate::library::ui::command::{Command, Item};

const FIELD_ID: &str = "library_rename";

pub(crate) struct Renaming {
    pub item: Item,
    text: String,
    /// Set until the field has been given the keyboard.
    fresh: bool,
}

impl Renaming {
    pub fn new(item: Item) -> Self {
        let text = item.path.name().to_owned();
        Self {
            item,
            text,
            fresh: true,
        }
    }

    /// Draws the field. Once the user is done it returns `Some`, holding the
    /// command unless they gave up or changed nothing.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: egui::Rect) -> Option<Option<Command>> {
        let id = egui::Id::new(FIELD_ID);
        let field = ui.put(rect, egui::TextEdit::singleline(&mut self.text).id(id));
        if std::mem::take(&mut self.fresh) {
            field.request_focus();
            // All selected, so that typing replaces the name.
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(self.text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
            return None;
        }
        if !field.lost_focus() {
            return None;
        }
        let gave_up = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let name = self.text.trim();
        let changed = !gave_up && !name.is_empty() && name != self.item.path.name();
        Some(changed.then(|| Command::Rename {
            item: self.item.clone(),
            name: name.to_owned(),
        }))
    }
}
