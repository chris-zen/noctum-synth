use eframe::egui;

use synth_desktop_core::render::Monitor;

use crate::{engine::SynthEngineControl, ui::widgets::framed_selectable};

pub(crate) const SEGMENT_GAP: f32 = 1.0;

/// Segmented control that picks the [`Monitor`] and silences the engine or not.
/// The audio input is the host's, and follows `monitor` after the page is drawn.
pub(crate) fn monitor_selector(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    monitor: &mut Monitor,
    master_volume: f32,
) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = SEGMENT_GAP;
        for choice in Monitor::ALL {
            if framed_selectable(ui, *monitor == choice, choice.label())
                .on_hover_text(choice.hover_text())
                .clicked()
            {
                *monitor = choice;
                apply(engine, choice, master_volume);
            }
        }
    });
}

fn apply(engine: &SynthEngineControl, monitor: Monitor, master_volume: f32) {
    if monitor.synth_muted() {
        engine.mute_all_layers();
    } else {
        engine.set_output_muted(false);
        engine.set_master_volume_audio_only(master_volume);
    }
}
