//! A drop-down list of the values of one choice.

use eframe::egui;

/// Returns the one that was clicked, which may be `selected` again, with the
/// response of the list.
pub fn choice_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    width: f32,
    selected: T,
    choices: impl IntoIterator<Item = T>,
    name: impl Fn(T) -> &'static str,
) -> egui::InnerResponse<Option<T>> {
    let mut clicked = None;
    let combo = egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(name(selected))
        .show_ui(ui, |ui| {
            for choice in choices {
                if ui
                    .selectable_label(selected == choice, name(choice))
                    .clicked()
                {
                    clicked = Some(choice);
                    ui.close();
                }
            }
        });
    egui::InnerResponse::new(clicked, combo.response)
}
