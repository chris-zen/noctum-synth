//! The dial and label of a knob, for one whose readout or scale is its own.

use eframe::egui;
use egui_knob::{Knob, KnobStyle};

use crate::widgets::{
    KNOB_FONT_SIZE, KNOB_LABEL_OVERLAP, KNOB_SIZE, KNOB_SWEEP_RANGE, KNOB_SWEEP_START,
};

/// The dial alone. It removes the vertical spacing of `ui`, so that what
/// follows sits close under it. A double click brings `value` to `reset_value`
/// and counts as a change.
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

    let before = *value;
    let mut response = ui.add(
        Knob::new(value, *range.start(), *range.end(), KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    // The knob resets the value without saying that it changed.
    if response.double_clicked() && *value != before {
        response.mark_changed();
    }
    response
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

#[cfg(test)]
mod tests {
    use eframe::egui;

    use crate::{layout_record::Screen, widgets::dial::dial};

    #[test]
    fn a_double_click_resets_and_says_so_once() {
        let mut screen = Screen::new(egui::vec2(200.0, 200.0), true);
        let mut value = 0.2_f32;
        let mut changes = 0;
        let mut page = |ui: &mut egui::Ui| {
            changes += usize::from(dial(ui, &mut value, 0.0..=1.0, 0.7).changed());
        };
        screen.settle(&mut page);
        let knob = screen.knobs()[0];
        screen.double_click(knob, &mut page);
        // On a value that is there already it changes nothing.
        screen.settle(&mut page);
        screen.double_click(knob, &mut page);
        assert_eq!((value, changes), (0.7, 1));
    }
}
