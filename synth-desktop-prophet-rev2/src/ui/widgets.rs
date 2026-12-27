use eframe::egui;

use synth_core::REV2_SHAPE_MOD_CENTER;
use synth_prophet::rev2::{
    ParamId,
    units::{
        FILTER_CUTOFF_A4_RAW, FILTER_CUTOFF_RAW_MAX, FILTER_KEY_TRACK_RAW_MAX, SHAPE_MOD_RAW_MAX,
        SHAPE_MOD_SCALE, cutoff_hz_to_raw, cutoff_raw_to_hz, key_track_from_raw, key_track_to_raw,
    },
};

pub use synth_desktop_core::widgets::{KNOB_SIZE, framed_selectable, framed_selectable_sized};
use synth_desktop_core::{
    note_name::NoteNaming,
    widgets::{
        KNOB_EDIT_MARGIN, KNOB_EDIT_WIDTH, KNOB_FONT_SIZE,
        dial::{dial, dial_label},
        discrete::discrete_knob,
        knob, knob_custom, knob_text_edit, knob_value_edit,
        log_hz::log_hz_knob,
        master,
        note::note_knob,
        toggle::toggle_sized,
        units::{format_hz_with_unit, parse_hz_text},
    },
};

use crate::engine::SynthEngineControl;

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
    if knob(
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

#[allow(clippy::too_many_arguments)]
pub fn param_knob_f32_custom(
    ui: &mut egui::Ui,
    label: impl Fn() -> String,
    display: impl Fn(f32) -> String,
    parse: impl Fn(&str, f32) -> Option<f32>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let changed = knob_custom(
        ui,
        &label,
        &display,
        &parse,
        value,
        range,
        reset_value,
        knob_edit_id(param),
    );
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

    let response = dial(ui, &mut panel, 0.0..=panel_max, panel_center);
    dial_label(ui, "Shape Mod");

    let text_color = ui.visuals().text_color();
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
    parse: impl Fn(&str, f32) -> Option<f32>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    reset_value: f32,
    params: [ParamId; 2],
    engine: &SynthEngineControl,
) -> bool {
    // Not `knob_edit_id`: each of these params also has a knob of its own.
    let edit_id = egui::Id::new(format!("knob_txt_linked_{params:?}"));
    let changed = knob_custom(
        ui,
        &label,
        &display,
        &parse,
        value,
        range,
        reset_value,
        edit_id,
    );
    if changed {
        for param in params {
            engine.set_param(param, *value);
        }
    }
    changed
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
    let edit_id = knob_edit_id(param);
    if log_hz_knob(ui, label, value_hz, min_hz..=max_hz, reset_hz, edit_id) {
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
    let response = dial(ui, &mut raw, 0.0..=max_raw, reset_raw);
    if response.changed() {
        raw = raw.round().clamp(0.0, max_raw);
        *value_hz = cutoff_raw_to_hz(raw as u16);
    }

    dial_label(ui, label);
    let text_color = ui.visuals().text_color();

    let edit_id = knob_edit_id(param);
    let font_id = egui::FontId::proportional(KNOB_FONT_SIZE);
    let current_hz = *value_hz;
    let edited = knob_text_edit(
        ui,
        edit_id,
        value_hz,
        min_hz,
        max_hz,
        format_hz_with_unit,
        |text| parse_hz_text(text, current_hz),
        font_id,
        text_color,
        KNOB_EDIT_WIDTH,
        KNOB_EDIT_MARGIN,
    );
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
    let changed = knob_custom(
        ui,
        &|| label.to_owned(),
        &|raw| format!("{:.0}", raw.round()),
        &|text, _| text.trim().parse().ok(),
        &mut raw,
        0.0..=max_raw,
        0.0,
        knob_edit_id(param),
    );
    if changed {
        *value = key_track_from_raw(raw.round().clamp(0.0, max_raw) as u16);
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
    let drag_id = discrete_knob_drag_id(param);
    if discrete_knob(ui, label, value, names, reset_value, drag_id) {
        engine.set_param(param, *value as f32);
    }
}

pub fn param_toggle_sized(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    label: &str,
    value: &mut bool,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    if toggle_sized(ui, size, label, value) {
        engine.set_param(param, if *value { 1.0 } else { 0.0 });
    }
}

pub fn master_volume(
    ui: &mut egui::Ui,
    value: &mut f32,
    engine: &SynthEngineControl,
    echo_midi: bool,
) {
    let edit_id = egui::Id::new("knob_txt_master_volume");
    if master::master_volume(ui, "Master", value, edit_id) && echo_midi {
        engine.set_master_volume(*value);
    }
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
    let edit_id = knob_edit_id(param);
    if note_knob(
        ui,
        label,
        value,
        range,
        reset_value,
        NoteNaming::Panel,
        edit_id,
    ) {
        engine.set_param(param, *value);
    }
}

/// Note a cutoff raw value sits at, with A4 = 440 Hz. This names an audio
/// frequency, shown in Hz beside it, so it does not use a Rev2 key numbering.
fn filter_cutoff_raw_to_note_name(raw: f32) -> String {
    NoteNaming::Concert.name(raw.round() as i32 - FILTER_CUTOFF_A4_RAW as i32 + 69)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::create_synth_engine_bridge;
    use synth_prophet::rev2::{EnvId, EnvParam, LfoParam, LfoSlot, OscParam, OscSlot};

    #[test]
    fn note_readout_under_the_cutoff_knob() {
        for (hz, name) in [(440.0, "A4"), (261.63, "C4"), (98.0, "G2"), (8.18, "C-1")] {
            let raw = cutoff_hz_to_raw(hz, FILTER_CUTOFF_RAW_MAX);
            assert_eq!(filter_cutoff_raw_to_note_name(f32::from(raw)), name);
        }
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
