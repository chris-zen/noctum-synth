//! The dial and label of a knob, for one whose readout or scale is its own.

use eframe::egui;
use egui_knob::{Knob, KnobStyle};

use crate::widgets::{
    KNOB_FONT_SIZE, KNOB_LABEL_OVERLAP, KNOB_SIZE, KNOB_SWEEP_RANGE, KNOB_SWEEP_START,
};

/// The dial alone. It removes the vertical spacing of `ui`, so that what
/// follows sits close under it.
pub fn dial(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
) -> egui::Response {
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;

    ui.spacing_mut().item_spacing.y = 0.0;

    ui.add(
        Knob::new(value, *range.start(), *range.end(), KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    )
}

/// The label under a dial.
pub fn dial_label(ui: &mut egui::Ui, label: &str) {
    let text_color = ui.visuals().text_color();
    ui.add_space(KNOB_LABEL_OVERLAP);
    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );
}
