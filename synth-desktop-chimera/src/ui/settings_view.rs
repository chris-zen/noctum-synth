//! Chimera's part of the Settings page.

use eframe::egui;

use synth_desktop_core::settings::panel;

/// Draws the panels. Returns whether every controller is to turn its first knob
/// again.
pub fn show(ui: &mut egui::Ui) -> bool {
    let mut reset = false;
    let width = ui.available_width();
    panel(ui, width, "MIDI Controllers", |ui, _| {
        ui.horizontal(|ui| {
            reset = ui.button("Reset MIDI map").clicked();
            ui.weak(
                "CC 70 to 79 turn the knobs again. Click the CC under a knob to teach it another.",
            );
        });
    });
    reset
}
