use eframe::egui;

use noctum_core::dsp::envelope::{
    DEFAULT_ATTACK_SECONDS, DEFAULT_DECAY_SECONDS, DEFAULT_RELEASE_SECONDS, DEFAULT_SUSTAIN_LEVEL,
    MIN_TIME_SECONDS,
};
use noctum_desktop_core::{
    layout::{CONTROL_CELL_H, control_cell, fixed_panel_scroll},
    widgets::units::{format_seconds_display, parse_seconds_text},
};
use noctum_hesper::instrument::{
    AmpParam, EnvId, EnvParam, LayerParam, LayerPatch, PanModMode, ParamId,
    units::{ENVELOPE_ATTACK_DECAY_MAX_SECONDS, ENVELOPE_RELEASE_MAX_SECONDS},
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::apply_param,
        widgets::{param_knob_f32, param_knob_f32_custom},
    },
};

const AMP_GRID_WIDTH: f32 = 320.0;

pub(crate) fn amplifier_module(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "amp_grid_scroll", AMP_GRID_WIDTH, |ui| {
        egui::Grid::new("amp_grid")
            .num_columns(5)
            .spacing(egui::vec2(12.0, 12.0))
            .show(ui, |ui| {
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Pan Sprd",
                        &mut layer.amplifier.pan_spread,
                        0.0..=1.0,
                        0.0,
                        ParamId::Amp(AmpParam::PanSpread),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Env Amt",
                        &mut layer.amplifier.env_amount,
                        0.0..=1.0,
                        1.0,
                        ParamId::Env(EnvId::Amp, EnvParam::Amount),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Velocity",
                        &mut layer.amplifier.velocity,
                        0.0..=1.0,
                        1.0,
                        ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Delay".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.amplifier.eg_delay,
                        0.0..=5.0,
                        0.0,
                        ParamId::Env(EnvId::Amp, EnvParam::Delay),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Prog Vol",
                        &mut layer.program_volume,
                        0.0..=1.0,
                        0.8,
                        ParamId::Layer(LayerParam::ProgramVolume),
                        engine,
                    );
                });
                ui.end_row();

                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Attack".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.amplifier.eg_attack,
                        MIN_TIME_SECONDS..=ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                        DEFAULT_ATTACK_SECONDS,
                        ParamId::Env(EnvId::Amp, EnvParam::Attack),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Decay".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.amplifier.eg_decay,
                        MIN_TIME_SECONDS..=ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                        DEFAULT_DECAY_SECONDS,
                        ParamId::Env(EnvId::Amp, EnvParam::Decay),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Sustain",
                        &mut layer.amplifier.eg_sustain,
                        0.0..=1.0,
                        DEFAULT_SUSTAIN_LEVEL,
                        ParamId::Env(EnvId::Amp, EnvParam::Sustain),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Release".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.amplifier.eg_release,
                        MIN_TIME_SECONDS..=ENVELOPE_RELEASE_MAX_SECONDS,
                        DEFAULT_RELEASE_SECONDS,
                        ParamId::Env(EnvId::Amp, EnvParam::Release),
                        engine,
                    );
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(82.0, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.label(egui::RichText::new("Pan Mode").strong());
                        ui.add_space(4.0);
                        egui::ComboBox::from_id_salt("amp_pan_mod_mode")
                            .width(76.0)
                            .selected_text(match layer.amplifier.pan_mod_mode {
                                PanModMode::Alternate => "Alternate",
                                PanModMode::Fixed => "Fixed",
                            })
                            .show_ui(ui, |ui| {
                                for (mode, label) in [
                                    (PanModMode::Alternate, "Alternate"),
                                    (PanModMode::Fixed, "Fixed"),
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut layer.amplifier.pan_mod_mode,
                                            mode,
                                            label,
                                        )
                                        .clicked()
                                    {
                                        apply_param(
                                            layer,
                                            engine,
                                            ParamId::Amp(AmpParam::PanModMode),
                                            mode.as_param(),
                                        );
                                    }
                                }
                            });
                    },
                );
                ui.end_row();
            });
    });
}
