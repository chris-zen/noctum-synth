use eframe::egui;

use noctum_desktop_core::{render::Monitor, widgets::framed_selectable};

pub const SEGMENT_GAP: f32 = 1.0;

/// Segmented control that picks the [`Monitor`]. Returns whether one was picked,
/// also the one that was on: that asks for its sound again.
pub fn source_selector(ui: &mut egui::Ui, monitor: &mut Monitor) -> bool {
    let mut picked = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = SEGMENT_GAP;
        for choice in Monitor::ALL {
            if framed_selectable(ui, *monitor == choice, choice.label())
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
