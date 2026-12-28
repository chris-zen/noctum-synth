//! The bar at the bottom: voices, the times of the audio callback, and why an
//! instrument could not be selected.

use eframe::egui;

use noctum_desktop_core::{host::EngineStatus, render::AudioMetrics};

pub fn status_bar(
    ui: &mut egui::Ui,
    status: EngineStatus,
    metrics: Option<AudioMetrics>,
    error: Option<&str>,
) {
    egui::Panel::bottom("status_bar").show_inside(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(format!(
                "Voices: {}/{}",
                status.active_voices, status.total_voices
            ));
            if let Some(metrics) = metrics {
                ui.separator();
                ui.label(metrics_text(&metrics));
            }
            if let Some(error) = error {
                ui.separator();
                let text = egui::RichText::new(error).color(ui.visuals().error_fg_color);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(error);
            }
        });
    });
}

fn metrics_text(metrics: &AudioMetrics) -> String {
    format!(
        "cb {:.2}/{:.2}ms  render {:.2}/{:.2}ms  deadline {:.2}ms  over {}/{} of {}",
        metrics.callback_avg_ms,
        metrics.callback_max_ms,
        metrics.render_avg_ms,
        metrics.render_max_ms,
        metrics.deadline_ms,
        metrics.overruns,
        metrics.render_overruns,
        metrics.callbacks,
    )
}
