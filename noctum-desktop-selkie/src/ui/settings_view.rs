//! Selkie's part of the Settings page.

use eframe::egui;
use noctum_core::midi::nrpn::ParamSend;

use noctum_desktop_core::settings::{panel, param_send};

/// Draws the panels. Returns whether every controller is to turn its first knob
/// again.
pub fn show(ui: &mut egui::Ui, send: &mut ParamSend) -> bool {
    let mut reset = false;
    let width = ui.available_width();
    panel(ui, width, "MIDI Controllers", |ui, _| {
        ui.horizontal(|ui| {
            reset = ui.button("Reset MIDI map").clicked();
            ui.weak("The main knobs get their controllers back. Right-click a knob to teach it another.");
        });
        param_send(ui, send);
    });
    reset
}
