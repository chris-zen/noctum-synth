//! The amount of a modulation route, a number to drag where a knob would not fit.

use eframe::egui;

/// `Amount` and its number, from -1 to 1. Returns whether `value` changed.
pub fn amount_drag(ui: &mut egui::Ui, value: &mut f32) -> bool {
    ui.horizontal(|ui| {
        ui.label("Amount");
        ui.add(
            egui::DragValue::new(value)
                .range(-1.0..=1.0)
                .speed(0.01)
                .fixed_decimals(2),
        )
        .changed()
    })
    .inner
}
