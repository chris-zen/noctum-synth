//! The waveforms of an LFO, one under the other.

use eframe::egui;

use crate::widgets::segmented::{segmented, stacked_segment};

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
        segmented(ui, |ui| {
            for (index, name) in names.iter().enumerate() {
                let button = egui::Button::selectable(selected == index, *name);
                let button = stacked_segment(ui, button, index, names.len());
                if ui.add_sized(BUTTON_SIZE, button).clicked() {
                    clicked = Some(index);
                }
            }
        });
    });
    egui::InnerResponse::new(clicked, buttons.response)
}
