//! A knob that steps through a list of names.

use eframe::egui;

use crate::widgets::{
    KNOB_FONT_SIZE,
    dial::{dial, dial_label},
};

/// Returns whether `value`, an index into `names`, changed, and the response of
/// the dial. `drag_id` keeps the position between two names while dragging.
pub fn discrete_knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut usize,
    names: &[&str],
    reset_value: usize,
    drag_id: egui::Id,
) -> (bool, egui::Response) {
    if names.is_empty() {
        return (false, ui.response());
    }
    let maximum = names.len() - 1;
    *value = (*value).min(maximum);
    let cached_drag = ui.memory_mut(|memory| memory.data.get_temp::<(f32, usize)>(drag_id));
    let mut knob_value = match cached_drag {
        Some((drag_value, snapped_value)) if snapped_value == *value => drag_value,
        _ => *value as f32,
    };
    let previous_value = *value;

    let response = dial(
        ui,
        &mut knob_value,
        0.0..=maximum as f32,
        reset_value.min(maximum) as f32,
    );
    let snapped_value = round_to_usize(knob_value).min(maximum);
    let changed = snapped_value != previous_value;
    if changed {
        *value = snapped_value;
    }
    let retained_drag_value = if response.dragged() {
        knob_value
    } else {
        *value as f32
    };
    ui.memory_mut(|memory| {
        memory
            .data
            .insert_temp(drag_id, (retained_drag_value, *value));
    });

    dial_label(ui, label);
    let text_color = ui.visuals().text_color();
    ui.label(
        egui::RichText::new(names[*value])
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );
    (changed, response)
}

fn round_to_usize(value: f32) -> usize {
    value.round().max(0.0) as usize
}
