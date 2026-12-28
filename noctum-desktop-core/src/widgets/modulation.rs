//! The parts of a route of a modulation matrix: its numbered button and its amount,
//! a number to drag where a knob would not fit.

use eframe::egui;

use crate::theme;

const SLOT_SIZE: egui::Vec2 = egui::vec2(28.0, 26.0);

/// The number of a route, filled while the route is in use. It takes clicks if
/// `sense` asks for them.
pub fn slot_button(
    ui: &mut egui::Ui,
    number: usize,
    in_use: bool,
    sense: egui::Sense,
) -> egui::Response {
    let mut button = egui::Button::new(number.to_string())
        .frame_when_inactive(true)
        .sense(sense);
    if in_use {
        button = button.fill(theme::active(ui.visuals()));
    }
    ui.add_sized(SLOT_SIZE, button)
}

/// `Amount` and its number, from -1 to 1. Returns the response of the number.
pub fn amount_drag(ui: &mut egui::Ui, value: &mut f32) -> egui::Response {
    ui.horizontal(|ui| {
        ui.label("Amount");
        ui.add(
            egui::DragValue::new(value)
                .range(-1.0..=1.0)
                .speed(0.01)
                .fixed_decimals(2),
        )
    })
    .inner
}
