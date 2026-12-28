//! The waveforms of an LFO, one under the other.

use eframe::egui;

use crate::widgets::framed_selectable_sized;

const BUTTON_SIZE: egui::Vec2 = egui::vec2(78.0, 22.0);

/// `Shape` and a button for each of `names`. Returns the one that was clicked, with
/// the response of the buttons.
pub fn shape_selector(
    ui: &mut egui::Ui,
    names: &[&str],
    selected: usize,
) -> egui::InnerResponse<Option<usize>> {
    let mut clicked = None;
    ui.label(egui::RichText::new("Shape").strong());
    ui.add_space(4.0);
    let buttons = ui.vertical(|ui| {
        for (index, name) in names.iter().enumerate() {
            if framed_selectable_sized(ui, BUTTON_SIZE, selected == index, *name).clicked() {
                clicked = Some(index);
            }
        }
    });
    egui::InnerResponse::new(clicked, buttons.response)
}
