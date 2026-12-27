//! An on/off button.

use eframe::egui;

use crate::widgets::framed_selectable_sized;

/// Returns whether a click changed `value`.
pub fn toggle_sized(ui: &mut egui::Ui, size: egui::Vec2, label: &str, value: &mut bool) -> bool {
    let clicked = framed_selectable_sized(ui, size, *value, label).clicked();
    if clicked {
        *value = !*value;
    }
    clicked
}
