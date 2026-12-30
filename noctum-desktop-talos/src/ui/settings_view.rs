//! Talos's part of the Settings page.

use eframe::egui;
use noctum_core::midi::nrpn::ParamSend;

use noctum_desktop_core::{
    settings::{panel, param_send},
    widgets::segmented::{segment, segmented},
};

/// Draws the panels. `patterns_change_now` is the setting of that name. Returns whether
/// every controller is to turn its first knob again.
pub fn show(ui: &mut egui::Ui, patterns_change_now: &mut bool, send: &mut ParamSend) -> bool {
    let mut reset = false;
    let width = ui.available_width();
    panel(ui, width, "MIDI Patterns", |ui, _| {
        ui.horizontal(|ui| {
            ui.label("Change");
            segmented(ui, |ui| {
                let choices = [(false, "At loop end"), (true, "At once")];
                for (index, (now, name)) in choices.into_iter().enumerate() {
                    let button = egui::Button::selectable(*patterns_change_now == now, name);
                    if ui.add(segment(ui, button, index, choices.len())).clicked() {
                        *patterns_change_now = now;
                    }
                }
            });
            ui.weak("MIDI notes 0 to 15 select patterns 1 to 16.");
        });
    });
    panel(ui, width, "MIDI Controllers", |ui, _| {
        ui.horizontal(|ui| {
            reset = ui.button("Reset MIDI map").clicked();
            ui.weak(
                "Each voice's level, tune, decay and color and the kit's main knobs get their controllers back. Right-click a knob to teach it another.",
            );
        });
        param_send(ui, send);
    });
    reset
}
