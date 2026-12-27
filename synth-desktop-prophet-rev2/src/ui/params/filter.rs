use eframe::egui;

use synth_core::dsp::{
    FilterType,
    envelope::{
        DEFAULT_ATTACK_SECONDS, DEFAULT_DECAY_SECONDS, DEFAULT_RELEASE_SECONDS,
        DEFAULT_SUSTAIN_LEVEL, MIN_TIME_SECONDS,
    },
};
use synth_desktop_core::widgets::units::{format_seconds_display, parse_seconds_text};
use synth_prophet::rev2::{
    EnvId, EnvParam, FilterParam, LayerPatch, ParamId,
    units::{ENVELOPE_ATTACK_DECAY_MAX_SECONDS, ENVELOPE_RELEASE_MAX_SECONDS},
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::layout::{
            CONTROL_CELL_H, CONTROL_CELL_W, apply_param, control_cell, fixed_panel_scroll,
        },
        widgets::{
            framed_selectable, param_knob_bipolar, param_knob_f32, param_knob_f32_custom,
            param_knob_filter_cutoff, param_knob_filter_key_amount,
        },
    },
};

const FILTER_GRID_WIDTH: f32 = 360.0;

pub(crate) fn filter_model_combo(
    ui: &mut egui::Ui,
    filter_type: &mut FilterType,
    engine: &SynthEngineControl,
) {
    egui::ComboBox::from_id_salt("filter_model")
        .selected_text(filter_type.name())
        .show_ui(ui, |ui| {
            for candidate in FilterType::ALL {
                let response = ui
                    .add_enabled(
                        candidate.is_implemented(),
                        egui::Button::selectable(*filter_type == candidate, candidate.name())
                            .frame_when_inactive(true),
                    )
                    .on_disabled_hover_text("Implemented in a later experiment phase");
                if response.clicked() {
                    *filter_type = candidate;
                    engine.set_filter_type(candidate);
                }
            }
        });
}

pub(crate) fn filter_module(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "filter_grid_scroll", FILTER_GRID_WIDTH, |ui| {
        egui::Grid::new("filter_grid")
            .num_columns(6)
            .spacing(egui::vec2(12.0, 12.0))
            .show(ui, |ui| {
                control_cell(ui, |ui| {
                    param_knob_filter_cutoff(
                        ui,
                        "Cutoff",
                        &mut layer.filter.cutoff,
                        ParamId::Filter(FilterParam::Cutoff),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Res",
                        &mut layer.filter.resonance,
                        0.0..=1.0,
                        0.0,
                        ParamId::Filter(FilterParam::Resonance),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_bipolar(
                        ui,
                        "Env Amt",
                        &mut layer.filter.env_amount,
                        0.0,
                        ParamId::Env(EnvId::Filter, EnvParam::Amount),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Velocity",
                        &mut layer.filter.velocity,
                        0.0..=1.0,
                        0.0,
                        ParamId::Env(EnvId::Filter, EnvParam::Velocity),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_filter_key_amount(
                        ui,
                        "Key Amt",
                        &mut layer.filter.key_track,
                        ParamId::Filter(FilterParam::KeyTrack),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Osc Mod",
                        &mut layer.filter.audio_mod,
                        0.0..=1.0,
                        0.0,
                        ParamId::Filter(FilterParam::AudioMod),
                        engine,
                    );
                });
                ui.end_row();

                ui.allocate_ui_with_layout(
                    egui::vec2(CONTROL_CELL_W, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.add_space(18.0);
                        pole_toggle(ui, layer, engine);
                    },
                );

                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Delay".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.filter.eg_delay,
                        0.0..=5.0,
                        0.0,
                        ParamId::Env(EnvId::Filter, EnvParam::Delay),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Attack".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.filter.eg_attack,
                        MIN_TIME_SECONDS..=ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                        DEFAULT_ATTACK_SECONDS,
                        ParamId::Env(EnvId::Filter, EnvParam::Attack),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Decay".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.filter.eg_decay,
                        MIN_TIME_SECONDS..=ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                        DEFAULT_DECAY_SECONDS,
                        ParamId::Env(EnvId::Filter, EnvParam::Decay),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Sustain",
                        &mut layer.filter.eg_sustain,
                        0.0..=1.0,
                        DEFAULT_SUSTAIN_LEVEL,
                        ParamId::Env(EnvId::Filter, EnvParam::Sustain),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Release".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.filter.eg_release,
                        MIN_TIME_SECONDS..=ENVELOPE_RELEASE_MAX_SECONDS,
                        DEFAULT_RELEASE_SECONDS,
                        ParamId::Env(EnvId::Filter, EnvParam::Release),
                        engine,
                    );
                });
                ui.end_row();
            });
    });
}

fn pole_toggle(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
    let four_pole = layer.filter.poles >= 4;
    if framed_selectable(ui, four_pole, "4 Pole").clicked() {
        apply_param(
            layer,
            engine,
            ParamId::Filter(FilterParam::Poles),
            if four_pole { 0.0 } else { 1.0 },
        );
    }
}
