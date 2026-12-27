//! A knob over note numbers, read out as note names.

use eframe::egui;

use crate::{
    note_name::NoteNaming,
    widgets::{
        knob_custom,
        units::{format_note_value, parse_note_value},
    },
};

/// Returns whether `value` changed. A note name or a number can be typed.
#[allow(clippy::too_many_arguments)]
pub fn note_knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    naming: NoteNaming,
    edit_id: egui::Id,
) -> bool {
    let max = *range.end();
    knob_custom(
        ui,
        &|| label.to_owned(),
        &|value| format_note_value(naming, value, max),
        &|text, _| parse_note_value(naming, text, max).or_else(|| text.trim().parse().ok()),
        value,
        range,
        reset_value,
        edit_id,
    )
    .changed()
}
