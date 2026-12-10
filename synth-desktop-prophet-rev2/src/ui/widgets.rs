use eframe::egui;
use egui_knob::{Knob, KnobStyle};

use synth_core::REV2_SHAPE_MOD_CENTER;
use synth_prophet::rev2::{
    ParamId,
    units::{
        FILTER_CUTOFF_A4_RAW, FILTER_CUTOFF_RAW_MAX, FILTER_KEY_TRACK_RAW_MAX, SHAPE_MOD_RAW_MAX,
        SHAPE_MOD_SCALE, cutoff_hz_to_raw, cutoff_raw_to_hz, key_track_from_raw, key_track_to_raw,
    },
};

use synth_desktop_core::note_name::NoteNaming;

use crate::engine::SynthEngineControl;

pub const KNOB_SIZE: f32 = 32.0;
pub const MASTER_KNOB_SIZE: f32 = 22.0;
pub const MASTER_KNOB_STROKE: f32 = 1.5;
pub const MASTER_FONT_SIZE: f32 = 12.0;
/// Height of a row that holds a small knob beside other controls.
pub const INLINE_KNOB_HEIGHT: f32 = MASTER_KNOB_SIZE + MASTER_KNOB_STROKE * 2.0;
const KNOB_FONT_SIZE: f32 = 11.0;
const KNOB_SWEEP_START: f32 = 1.0 / 12.0;
const KNOB_SWEEP_RANGE: f32 = 10.0 / 12.0;
const KNOB_LABEL_OVERLAP: f32 = -6.0;

pub fn param_knob_f32(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    param_knob_f32_offset(ui, label, value, range, reset_value, 0.0, param, engine);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn param_knob_f32_offset(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    display_offset: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    if param_knob_f32_offset_inner(
        ui,
        label,
        value,
        range,
        reset_value,
        display_offset,
        knob_edit_id(param),
    ) {
        engine.set_param(param, *value);
    }
}

fn param_knob_f32_offset_inner(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    display_offset: f32,
    edit_id: egui::Id,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let mut knob_value = *value;
    let format_fn = format_knob_value(min - display_offset, max - display_offset);

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut knob_value, min, max, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    if response.changed() {
        *value = knob_value;
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);

    let edited = knob_value_edit(
        ui,
        edit_id,
        value,
        min,
        max,
        display_offset,
        &format_fn,
        font_id,
        text_color,
    );

    edited || response.changed()
}

#[allow(clippy::too_many_arguments)]
pub fn param_knob_f32_custom(
    ui: &mut egui::Ui,
    label: impl Fn() -> String,
    display: impl Fn(f32) -> String,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let changed = param_knob_f32_custom_inner(ui, &label, &display, value, range, reset_value, 0.0);
    if changed {
        engine.set_param(param, *value);
    }
}

pub fn param_knob_shape_mod(
    ui: &mut egui::Ui,
    value: &mut f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let panel_max = f32::from(SHAPE_MOD_RAW_MAX);
    let panel_center = REV2_SHAPE_MOD_CENTER * SHAPE_MOD_SCALE;
    let drag_id = shape_mod_knob_drag_id(param);
    let edit_id = knob_edit_id(param);
    let cached = ui.memory_mut(|memory| memory.data.get_temp::<(f32, f32)>(drag_id));
    let mut panel = match cached {
        Some((drag_panel, synced)) if (synced - *value).abs() <= f32::EPSILON => drag_panel,
        _ => (*value * SHAPE_MOD_SCALE).clamp(0.0, panel_max),
    };

    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut panel, 0.0, panel_max, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(panel_center)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new("Shape Mod")
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let edited = knob_value_edit(
        ui,
        edit_id,
        &mut panel,
        0.0,
        panel_max,
        0.0,
        |value| format!("{value:.0}"),
        egui::FontId::proportional(KNOB_FONT_SIZE),
        text_color,
    );

    let normalized = (panel / SHAPE_MOD_SCALE).clamp(0.0, panel_max / SHAPE_MOD_SCALE);
    let changed = (edited || response.changed() || response.double_clicked())
        && (*value - normalized).abs() > f32::EPSILON;
    if changed {
        *value = normalized;
        engine.set_param(param, *value);
    }

    let edit_focused = ui.memory(|memory| memory.has_focus(edit_id));
    let retained_panel = if response.dragged() || edit_focused {
        panel
    } else {
        (*value * SHAPE_MOD_SCALE).clamp(0.0, panel_max)
    };
    ui.memory_mut(|memory| {
        memory.data.insert_temp(drag_id, (retained_panel, *value));
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn linked_param_knob_f32_custom(
    ui: &mut egui::Ui,
    label: impl Fn() -> String,
    display: impl Fn(f32) -> String,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    params: [ParamId; 2],
    engine: &SynthEngineControl,
) -> bool {
    let changed = param_knob_f32_custom_inner(ui, &label, &display, value, range, reset_value, 0.0);
    if changed {
        for param in params {
            engine.set_param(param, *value);
        }
    }
    changed
}

fn param_knob_f32_custom_inner(
    ui: &mut egui::Ui,
    label: &impl Fn() -> String,
    display: &impl Fn(f32) -> String,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    _display_offset: f32,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let mut knob_value = *value;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut knob_value, min, max, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    if response.changed() {
        *value = knob_value;
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label())
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    ui.label(
        egui::RichText::new(display(*value))
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    response.changed()
}

pub fn param_knob_bipolar(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    reset_value: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    param_knob_f32(ui, label, value, -1.0..=1.0, reset_value, param, engine);
}

#[allow(clippy::too_many_arguments)]
pub fn param_knob_log_hz(
    ui: &mut egui::Ui,
    label: &str,
    value_hz: &mut f32,
    min_hz: f32,
    max_hz: f32,
    reset_hz: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let min_log = min_hz.ln();
    let max_log = max_hz.ln();
    let log_range = max_log - min_log;
    let mut normalized = ((*value_hz).clamp(min_hz, max_hz).ln() - min_log) / log_range;
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let reset_normalized = (reset_hz.clamp(min_hz, max_hz).ln() - min_log) / log_range;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut normalized, 0.0, 1.0, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_normalized)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );

    if response.changed() {
        *value_hz = (min_log + normalized.clamp(0.0, 1.0) * log_range).exp();
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let edit_id = knob_edit_id(param);
    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);

    let edited = knob_value_edit(
        ui, edit_id, value_hz, min_hz, max_hz, 0.0, format_hz, font_id, text_color,
    );

    if edited || response.changed() {
        engine.set_param(param, *value_hz);
    }
}

pub fn param_knob_filter_cutoff(
    ui: &mut egui::Ui,
    label: &str,
    value_hz: &mut f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let max_raw = f32::from(FILTER_CUTOFF_RAW_MAX);
    let min_hz = cutoff_raw_to_hz(0);
    let max_hz = cutoff_raw_to_hz(FILTER_CUTOFF_RAW_MAX);
    let reset_raw = max_raw;
    let mut raw = f32::from(cutoff_hz_to_raw(*value_hz, FILTER_CUTOFF_RAW_MAX));
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut raw, 0.0, max_raw, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_raw)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );

    if response.changed() {
        raw = raw.round().clamp(0.0, max_raw);
        *value_hz = cutoff_raw_to_hz(raw as u16);
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let edit_id = knob_edit_id(param);
    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);
    let edited =
        knob_filter_cutoff_hz_edit(ui, edit_id, value_hz, min_hz, max_hz, font_id, text_color);
    if edited {
        *value_hz = cutoff_raw_to_hz(cutoff_hz_to_raw(*value_hz, FILTER_CUTOFF_RAW_MAX));
    }

    ui.label(
        egui::RichText::new(filter_cutoff_raw_to_note_name(f32::from(cutoff_hz_to_raw(
            *value_hz,
            FILTER_CUTOFF_RAW_MAX,
        ))))
        .font(egui::FontId::proportional(KNOB_FONT_SIZE - 1.0))
        .color(text_color.gamma_multiply(0.75)),
    );

    if edited || response.changed() {
        engine.set_param(param, *value_hz);
    }
}

pub fn param_knob_filter_key_amount(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let max_raw = f32::from(FILTER_KEY_TRACK_RAW_MAX);
    let mut raw = f32::from(key_track_to_raw(*value));
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut raw, 0.0, max_raw, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(0.0)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    if response.changed() {
        raw = raw.round().clamp(0.0, max_raw);
        *value = key_track_from_raw(raw as u16);
    }

    ui.add_space(KNOB_LABEL_OVERLAP);
    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let edit_id = knob_edit_id(param);
    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);
    let format_raw = format_knob_value(0.0, max_raw);
    let edited = knob_value_edit(
        ui,
        edit_id,
        &mut raw,
        0.0,
        max_raw,
        0.0,
        &format_raw,
        font_id,
        text_color,
    );
    if edited {
        raw = raw.round().clamp(0.0, max_raw);
        *value = key_track_from_raw(raw as u16);
    }

    if edited || response.changed() {
        engine.set_param(param, *value);
    }
}

pub fn param_knob_discrete(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut usize,
    names: &[&str],
    reset_value: usize,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    if names.is_empty() {
        return;
    }
    let maximum = names.len() - 1;
    *value = (*value).min(maximum);
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let drag_id = discrete_knob_drag_id(param);
    let cached_drag = ui.memory_mut(|memory| memory.data.get_temp::<(f32, usize)>(drag_id));
    let mut knob_value = match cached_drag {
        Some((drag_value, snapped_value)) if snapped_value == *value => drag_value,
        _ => *value as f32,
    };
    let previous_value = *value;

    ui.spacing_mut().item_spacing.y = 0.0;
    let response = ui.add(
        Knob::new(&mut knob_value, 0.0, maximum as f32, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value.min(maximum) as f32)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    let snapped_value = round_to_usize(knob_value).min(maximum);
    if snapped_value != previous_value {
        *value = snapped_value;
        engine.set_param(param, *value as f32);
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

    ui.add_space(KNOB_LABEL_OVERLAP);
    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );
    ui.label(
        egui::RichText::new(names[*value])
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );
}

fn round_to_usize(value: f32) -> usize {
    value.round().max(0.0) as usize
}

pub fn param_toggle_sized(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    label: &str,
    value: &mut bool,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    if framed_selectable_sized(ui, size, *value, label).clicked() {
        *value = !*value;
        engine.set_param(param, if *value { 1.0 } else { 0.0 });
    }
}

pub fn framed_selectable<'a>(
    ui: &mut egui::Ui,
    selected: bool,
    label: impl egui::IntoAtoms<'a>,
) -> egui::Response {
    ui.add(egui::Button::selectable(selected, label).frame_when_inactive(true))
}

pub fn framed_selectable_sized<'a>(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    selected: bool,
    label: impl egui::IntoAtoms<'a>,
) -> egui::Response {
    ui.add_sized(
        size,
        egui::Button::selectable(selected, label).frame_when_inactive(true),
    )
}

pub fn master_volume(
    ui: &mut egui::Ui,
    value: &mut f32,
    engine: &SynthEngineControl,
    echo_midi: bool,
) {
    let mut knob_value = *value;
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let font_id = egui::FontId::proportional(MASTER_FONT_SIZE);
    let knob_visual = INLINE_KNOB_HEIGHT;
    let row_width = 160.0;

    ui.allocate_ui_with_layout(
        egui::vec2(row_width, knob_visual),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            ui.label(
                egui::RichText::new("Master")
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
            if knob_response.changed() {
                *value = knob_value;
                if echo_midi {
                    engine.set_master_volume(*value);
                }
            }

            let edit_id = egui::Id::new("knob_txt_master_volume");

            let mut edit_text = ui
                .memory_mut(|mem| mem.data.get_temp::<String>(edit_id))
                .unwrap_or_default();

            let edit_has_focus = ui.memory(|mem| mem.has_focus(edit_id));
            if !edit_has_focus {
                edit_text = format_master_volume(*value);
            }

            if edit_text.is_empty() {
                edit_text = format_master_volume(*value);
            }

            let edit_response = ui.add(
                egui::TextEdit::singleline(&mut edit_text)
                    .id(edit_id)
                    .font(font_id)
                    .desired_width(56.0)
                    .margin(egui::Margin::ZERO)
                    .horizontal_align(egui::Align::Center)
                    .vertical_align(egui::Align::Center)
                    .frame(egui::Frame::NONE)
                    .text_color(text_color),
            );

            let apply = edit_response.lost_focus() && !edit_text.trim().is_empty();
            if apply {
                if let Some(new_linear) = parse_master_volume(&edit_text) {
                    if (*value - new_linear).abs() > f32::EPSILON {
                        *value = new_linear;
                        if echo_midi {
                            engine.set_master_volume(*value);
                        }
                    }
                    edit_text = format_master_volume(*value);
                } else {
                    edit_text = format_master_volume(*value);
                }
            }

            ui.memory_mut(|mem| mem.data.insert_temp(edit_id, edit_text));
        },
    );
}

/// The sequence length as a small knob with its value beside it. Returns
/// whether it changed.
pub fn length_knob(ui: &mut egui::Ui, length: &mut u8, max: u8) -> bool {
    let previous = *length;
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    ui.label("Length");

    let (rect, _) =
        ui.allocate_exact_size(egui::Vec2::splat(INLINE_KNOB_HEIGHT), egui::Sense::hover());
    // As in `master_volume`: the knob allocates more height than it paints.
    let mut knob_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.translate(egui::vec2(0.0, MASTER_KNOB_STROKE)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    // The knob moves in fractions, so a drag keeps its own value.
    let drag_id = egui::Id::new(("knob_drag_sequence_length", max));
    let mut value = match ui.data(|data| data.get_temp::<(f32, u8)>(drag_id)) {
        Some((value, snapped)) if snapped == previous => value,
        _ => f32::from(previous),
    };
    let response = knob_ui.add(
        Knob::new(&mut value, 1.0, f32::from(max), KnobStyle::Wiper)
            .with_size(MASTER_KNOB_SIZE)
            .with_stroke_width(MASTER_KNOB_STROKE)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(16.0)
            .with_background_arc(false)
            .with_show_filled_segments(false),
    );
    if response.changed() {
        *length = value.round().clamp(1.0, f32::from(max)) as u8;
    }
    let retained = if response.dragged() {
        value
    } else {
        f32::from(*length)
    };
    ui.data_mut(|data| data.insert_temp(drag_id, (retained, *length)));

    ui.add(egui::DragValue::new(length).range(1..=max).speed(0.2))
        .on_hover_text(format!(
            "Steps the sequence plays before it loops (1-{max})"
        ));
    *length != previous
}

pub fn param_knob_note(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let min = *range.start();
    let max = *range.end();
    let text_color = ui.visuals().text_color();
    let knob_color = ui.visuals().widgets.inactive.fg_stroke.color;
    let accent = ui.visuals().selection.bg_fill;
    let mut knob_value = *value;

    ui.spacing_mut().item_spacing.y = 0.0;

    let response = ui.add(
        Knob::new(&mut knob_value, min, max, KnobStyle::Wiper)
            .with_size(KNOB_SIZE)
            .with_stroke_width(2.0)
            .with_colors(knob_color, accent, text_color)
            .with_sweep_range(KNOB_SWEEP_START, KNOB_SWEEP_RANGE)
            .with_double_click_reset(reset_value)
            .with_background_arc(true)
            .with_show_filled_segments(true),
    );
    if response.changed() {
        *value = knob_value;
    }

    ui.add_space(KNOB_LABEL_OVERLAP);

    ui.label(
        egui::RichText::new(label)
            .font(egui::FontId::proportional(KNOB_FONT_SIZE))
            .color(text_color),
    );

    let edit_id = knob_edit_id(param);
    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);

    let edited = knob_note_edit(ui, edit_id, value, min, max, font_id, text_color);

    if edited || response.changed() {
        engine.set_param(param, *value);
    }
}

fn format_hz(value: f32) -> String {
    if value >= 100.0 {
        format!("{value:.0}")
    } else if value >= 10.0 {
        format!("{value:.1}")
    } else if value >= 1.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.3}")
    }
}

fn format_filter_cutoff_hz(value: f32) -> String {
    if value >= 1000.0 {
        format!("{:.2} kHz", value / 1000.0)
    } else if value >= 100.0 {
        format!("{value:.0} Hz")
    } else if value >= 10.0 {
        format!("{value:.1} Hz")
    } else {
        format!("{value:.2} Hz")
    }
}

fn parse_hz_text(text: &str) -> Option<f32> {
    let trimmed = text.trim().to_ascii_lowercase();
    let (number, scale) = if let Some(rest) = trimmed.strip_suffix("khz") {
        (rest.trim(), 1000.0)
    } else if let Some(rest) = trimmed.strip_suffix("hz") {
        (rest.trim(), 1.0)
    } else {
        (trimmed.as_str(), 1.0)
    };
    Some(number.parse::<f32>().ok()? * scale)
}

fn knob_filter_cutoff_hz_edit(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    value_hz: &mut f32,
    min_hz: f32,
    max_hz: f32,
    font_id: egui::FontId,
    text_color: egui::Color32,
) -> bool {
    let mut edit_text = ui
        .memory_mut(|mem| mem.data.get_temp::<String>(edit_id))
        .unwrap_or_default();

    let edit_has_focus = ui.memory(|mem| mem.has_focus(edit_id));
    if !edit_has_focus {
        edit_text = format_filter_cutoff_hz(*value_hz);
    }
    if edit_text.is_empty() {
        edit_text = format_filter_cutoff_hz(*value_hz);
    }

    let edit_response = ui.add(
        egui::TextEdit::singleline(&mut edit_text)
            .id(edit_id)
            .font(font_id)
            .desired_width(64.0)
            .horizontal_align(egui::Align::Center)
            .frame(egui::Frame::NONE)
            .text_color(text_color),
    );

    let mut changed = false;
    if edit_response.lost_focus() && !edit_text.trim().is_empty() {
        if let Some(parsed) = parse_hz_text(&edit_text) {
            let clamped = parsed.clamp(min_hz, max_hz);
            if (*value_hz - clamped).abs() > f32::EPSILON {
                *value_hz = clamped;
                changed = true;
            }
        }
        edit_text = format_filter_cutoff_hz(*value_hz);
    }

    ui.memory_mut(|mem| mem.data.insert_temp(edit_id, edit_text));
    changed
}

fn format_knob_value(min: f32, max: f32) -> impl Fn(f32) -> String + 'static {
    move |value| {
        if min < 0.0 && max <= 1.0 {
            format!("{value:+.2}")
        } else if max >= 16.0 {
            format!("{value:.0}")
        } else {
            format!("{value:.2}")
        }
    }
}

pub(crate) fn format_seconds_display(seconds: f32) -> String {
    if seconds < 1.0 {
        format!("{:.0}\u{a0}ms", seconds * 1000.0)
    } else {
        format!("{:.2}\u{a0}s", seconds)
    }
}

fn value_to_note_name(value: f32) -> String {
    NoteNaming::Panel.name(value.clamp(0.0, 120.0) as i32)
}

/// Name of the pitch a cutoff raw value sits at.
fn filter_cutoff_raw_to_note_name(raw: f32) -> String {
    NoteNaming::Keyboard.name(raw.round() as i32 - FILTER_CUTOFF_A4_RAW as i32 + 69)
}

fn parse_note_name(text: &str) -> Option<f32> {
    NoteNaming::Panel
        .parse(text)
        .filter(|value| *value <= 120)
        .map(f32::from)
}

fn knob_note_edit(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    value: &mut f32,
    min: f32,
    max: f32,
    font_id: egui::FontId,
    text_color: egui::Color32,
) -> bool {
    let mut edit_text = ui
        .memory_mut(|mem| mem.data.get_temp::<String>(edit_id))
        .unwrap_or_default();

    let edit_has_focus = ui.memory(|mem| mem.has_focus(edit_id));

    if !edit_has_focus {
        edit_text = value_to_note_name(*value);
    }

    if edit_text.is_empty() {
        edit_text = value_to_note_name(*value);
    }

    let edit_response = ui.add(
        egui::TextEdit::singleline(&mut edit_text)
            .id(edit_id)
            .font(font_id)
            .horizontal_align(egui::Align::Center)
            .frame(egui::Frame::NONE)
            .text_color(text_color),
    );

    let mut changed = false;
    if edit_response.lost_focus() && !edit_text.trim().is_empty() {
        let new_val = parse_note_name(&edit_text)
            .or_else(|| edit_text.trim().parse::<f32>().ok())
            .unwrap_or(*value)
            .clamp(min, max);

        if (*value - new_val).abs() > f32::EPSILON {
            *value = new_val;
            changed = true;
        }
        edit_text = value_to_note_name(*value);
    }

    ui.memory_mut(|mem| mem.data.insert_temp(edit_id, edit_text));
    changed
}

fn linear_gain_to_db(linear: f32) -> f32 {
    if linear <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * linear.log10()
    }
}

fn db_to_linear_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0).clamp(0.0, 1.0)
}

fn format_master_volume(linear: f32) -> String {
    let db = linear_gain_to_db(linear);
    if db.is_infinite() {
        "-inf dB".to_string()
    } else {
        format!("{db:.1} dB")
    }
}

fn parse_master_volume(input: &str) -> Option<f32> {
    let trimmed = input.trim().to_lowercase();
    if trimmed == "-inf" || trimmed == "-∞" {
        Some(0.0)
    } else if let Ok(db) = trimmed.replace("db", "").trim().parse::<f32>() {
        Some(db_to_linear_gain(db))
    } else {
        None
    }
}

fn knob_edit_id(param: ParamId) -> egui::Id {
    egui::Id::new(format!("knob_txt_{param:?}"))
}

fn discrete_knob_drag_id(param: ParamId) -> egui::Id {
    egui::Id::new(format!("knob_discrete_drag_{param:?}"))
}

fn shape_mod_knob_drag_id(param: ParamId) -> egui::Id {
    egui::Id::new(format!("knob_shape_mod_drag_{param:?}"))
}

#[allow(clippy::too_many_arguments)]
fn knob_value_edit(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    value: &mut f32,
    min: f32,
    max: f32,
    display_offset: f32,
    format: impl Fn(f32) -> String,
    font_id: egui::FontId,
    text_color: egui::Color32,
) -> bool {
    let display = *value - display_offset;
    let mut edit_text = ui
        .memory_mut(|mem| mem.data.get_temp::<String>(edit_id))
        .unwrap_or_default();

    let edit_has_focus = ui.memory(|mem| mem.has_focus(edit_id));

    if !edit_has_focus {
        edit_text = format(display);
    }

    if edit_text.is_empty() {
        edit_text = format(display);
    }

    let edit_response = ui.add(
        egui::TextEdit::singleline(&mut edit_text)
            .id(edit_id)
            .font(font_id)
            .horizontal_align(egui::Align::Center)
            .frame(egui::Frame::NONE)
            .text_color(text_color),
    );

    let mut changed = false;
    if edit_response.lost_focus() && !edit_text.trim().is_empty() {
        if let Ok(new_val) = edit_text.trim().parse::<f32>() {
            let clamped = (new_val + display_offset).clamp(min, max);
            if (*value - clamped).abs() > f32::EPSILON {
                *value = clamped;
                changed = true;
            }
            edit_text = format(*value - display_offset);
        } else {
            edit_text = format(*value - display_offset);
        }
    }

    ui.memory_mut(|mem| mem.data.insert_temp(edit_id, edit_text));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::create_synth_engine_bridge;
    use synth_prophet::rev2::{EnvId, EnvParam, LfoParam, LfoSlot, OscParam, OscSlot};

    #[test]
    fn note_readouts_under_the_knobs() {
        assert_eq!(filter_cutoff_raw_to_note_name(FILTER_CUTOFF_A4_RAW), "A3");
        assert_eq!(value_to_note_name(24.0), "C2");
        assert_eq!(parse_note_name("C2"), Some(24.0));
        assert_eq!(parse_note_name("C10"), Some(120.0));
        assert_eq!(parse_note_name("C#10"), None);
    }

    #[test]
    fn format_seconds_display_switches_units_at_one_second() {
        assert_eq!(format_seconds_display(0.0), "0\u{a0}ms");
        assert_eq!(format_seconds_display(0.003), "3\u{a0}ms");
        assert_eq!(format_seconds_display(0.5), "500\u{a0}ms");
        assert_eq!(format_seconds_display(0.999), "999\u{a0}ms");
        assert_eq!(format_seconds_display(1.0), "1.00\u{a0}s");
        assert_eq!(format_seconds_display(24.66), "24.66\u{a0}s");
    }

    #[test]
    fn idle_knobs_do_not_change_parameter_bits() {
        let (_audio, bridge) = create_synth_engine_bridge(1);
        let mut envelope = 1.0635071_f32;
        let mut frequency = 0.26123878_f32;
        let mut note = 61.23457_f32;
        let mut master = 0.08661418_f32;
        let expected = [
            envelope.to_bits(),
            frequency.to_bits(),
            note.to_bits(),
            master.to_bits(),
        ];

        egui::__run_test_ui(|ui| {
            param_knob_f32(
                ui,
                "Attack",
                &mut envelope,
                0.0005..=synth_prophet::rev2::units::ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                0.0005,
                ParamId::Env(EnvId::Filter, EnvParam::Attack),
                &bridge.control,
            );
            param_knob_log_hz(
                ui,
                "Frequency",
                &mut frequency,
                0.022,
                30.0,
                1.0,
                ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
                &bridge.control,
            );
            param_knob_note(
                ui,
                "Note",
                &mut note,
                0.0..=120.0,
                60.0,
                ParamId::rev2_osc(OscSlot::Osc1, OscParam::Pitch),
                &bridge.control,
            );
            master_volume(ui, &mut master, &bridge.control, true);
        });

        assert_eq!(
            [
                envelope.to_bits(),
                frequency.to_bits(),
                note.to_bits(),
                master.to_bits(),
            ],
            expected
        );
    }
}
