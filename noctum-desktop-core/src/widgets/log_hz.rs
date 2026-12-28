//! A frequency knob with a logarithmic sweep.

use eframe::egui;

use crate::widgets::{
    KNOB_FONT_SIZE,
    dial::{dial, dial_label},
    knob_value_edit,
    units::format_hz,
};

/// Returns whether `value_hz` changed.
pub fn log_hz_knob(
    ui: &mut egui::Ui,
    label: &str,
    value_hz: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_hz: f32,
    edit_id: egui::Id,
) -> bool {
    let min_hz = *range.start();
    let max_hz = *range.end();
    let min_log = min_hz.ln();
    let max_log = max_hz.ln();
    let log_range = max_log - min_log;
    let mut normalized = ((*value_hz).clamp(min_hz, max_hz).ln() - min_log) / log_range;
    let text_color = ui.visuals().text_color();
    let reset_normalized = (reset_hz.clamp(min_hz, max_hz).ln() - min_log) / log_range;

    let response = dial(ui, &mut normalized, 0.0..=1.0, reset_normalized);
    if response.changed() {
        *value_hz = (min_log + normalized.clamp(0.0, 1.0) * log_range).exp();
    }

    dial_label(ui, label);

    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);
    let edited = knob_value_edit(
        ui, edit_id, value_hz, min_hz, max_hz, 0.0, format_hz, font_id, text_color,
    );

    edited || response.changed()
}
