use eframe::egui;

use noctum_desktop_core::{
    render::Monitor,
    widgets::segmented::{segment, segmented},
};

/// Segmented control that picks the [`Monitor`]. Returns whether one was picked,
/// also the one that was on: that asks for its sound again.
pub fn source_selector(ui: &mut egui::Ui, monitor: &mut Monitor) -> bool {
    let mut picked = false;
    segmented(ui, |ui| {
        for (index, choice) in Monitor::ALL.into_iter().enumerate() {
            let button = egui::Button::selectable(*monitor == choice, choice.label());
            if ui
                .add(segment(ui, button, index, Monitor::ALL.len()))
                .on_hover_text(choice.hover_text())
                .clicked()
            {
                *monitor = choice;
                picked = true;
            }
        }
    });
    picked
}
