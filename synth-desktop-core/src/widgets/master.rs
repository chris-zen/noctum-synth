//! A small volume knob in a row, read out in dB.

use eframe::egui;
use egui_knob::{Knob, KnobStyle};

use crate::widgets::{
    KNOB_SWEEP_RANGE, KNOB_SWEEP_START, knob_text_edit,
    units::{format_gain_db, parse_gain_db},
};

pub const MASTER_KNOB_SIZE: f32 = 22.0;
pub const MASTER_KNOB_STROKE: f32 = 1.5;
pub const MASTER_FONT_SIZE: f32 = 12.0;
/// Height of a row that holds a small knob beside other controls.
pub const INLINE_KNOB_HEIGHT: f32 = MASTER_KNOB_SIZE + MASTER_KNOB_STROKE * 2.0;

/// `value` is a linear gain from 0 to 1. Returns whether it changed.
pub fn master_volume(ui: &mut egui::Ui, label: &str, value: &mut f32, edit_id: egui::Id) -> bool {
    let mut knob_value = *value;
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let font_id = egui::FontId::proportional(MASTER_FONT_SIZE);
    let knob_visual = INLINE_KNOB_HEIGHT;
    let row_width = 160.0;
    let mut changed = false;

    ui.allocate_ui_with_layout(
        egui::vec2(row_width, knob_visual),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            ui.label(
                egui::RichText::new(label)
                    .font(font_id.clone())
                    .color(text_color),
            );

            let (knob_rect, _) =
                ui.allocate_exact_size(egui::vec2(knob_visual, knob_visual), egui::Sense::hover());
            // The knob allocates more height than it paints, so it gets a child
            // that cannot push the rest of the row down. The offset centres the
            // painted dial in `knob_rect`.
            let mut knob_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(knob_rect.translate(egui::vec2(0.0, MASTER_KNOB_STROKE)))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let knob_response = knob_ui.add(
                Knob::new(&mut knob_value, 0.0, 1.0, KnobStyle::Wiper)
                    .with_size(MASTER_KNOB_SIZE)
                    .with_stroke_width(MASTER_KNOB_STROKE)
                    .with_colors(knob_color, accent, text_color)
                    .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
                    .with_double_click_reset(1.0)
                    .with_background_arc(false)
                    .with_show_filled_segments(false),
            );
            // The knob resets the value on a double click without saying so.
            let reset = knob_response.double_clicked() && knob_value != *value;
            if knob_response.changed() || reset {
                *value = knob_value;
                changed = true;
            }

            changed |= knob_text_edit(
                ui,
                edit_id,
                value,
                0.0,
                1.0,
                format_gain_db,
                parse_gain_db,
                font_id,
                text_color,
                56.0,
                egui::Margin::ZERO,
            );
        },
    );
    changed
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use crate::{layout_record::Screen, widgets::master::master_volume};

    #[test]
    fn a_double_click_brings_full_volume() {
        let mut screen = Screen::new(egui::vec2(300.0, 100.0), true);
        let mut value = 0.3_f32;
        let mut changed = false;
        let mut page = |ui: &mut egui::Ui| {
            changed |= master_volume(ui, "Master", &mut value, egui::Id::new("m"));
        };
        screen.settle(&mut page);
        let label = screen.texts()[0].1;
        // The small dial is right of its name.
        let knob = egui::pos2(label.right() + 16.0, label.center().y);
        screen.double_click(knob, &mut page);
        assert_eq!((value, changed), (1.0, true));
    }

    #[test]
    fn an_idle_knob_does_not_change_the_bits_of_its_value() {
        let mut value = 0.08661418_f32;
        egui::__run_test_ui(|ui| {
            assert!(!master_volume(ui, "Master", &mut value, egui::Id::new("m")));
        });
        assert_eq!(value.to_bits(), 0.08661418_f32.to_bits());
    }
}
