use eframe::egui;

use synth_core::dsp::envelope::{
    DEFAULT_ATTACK_SECONDS, DEFAULT_DECAY_SECONDS, DEFAULT_RELEASE_SECONDS, DEFAULT_SUSTAIN_LEVEL,
    MIN_TIME_SECONDS,
};
use synth_desktop_core::widgets::units::{format_seconds_display, parse_seconds_text};
use synth_prophet::rev2::{
    AuxEnvParam, EnvId, EnvParam, LayerPatch, ModDestination, ParamId,
    units::{ENVELOPE_ATTACK_DECAY_MAX_SECONDS, ENVELOPE_RELEASE_MAX_SECONDS},
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::layout::{
            CONTROL_CELL_H, CONTROL_CELL_W, apply_param, control_cell, fixed_panel_scroll,
        },
        widgets::{KNOB_SIZE, param_knob_bipolar, param_knob_f32, param_knob_f32_custom},
    },
};

const AUX_GRID_WIDTH: f32 = 360.0;
const DEST_CELL_W: f32 = 112.0;

pub(crate) fn auxiliary_envelope_module(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "aux_envelope_grid_scroll", AUX_GRID_WIDTH, |ui| {
        egui::Grid::new("aux_envelope_grid")
            .num_columns(5)
            .spacing(egui::vec2(12.0, 12.0))
            .show(ui, |ui| {
                control_cell(ui, |ui| {
                    param_knob_bipolar(
                        ui,
                        "Env Amt",
                        &mut layer.aux_envelope.amount,
                        0.0,
                        ParamId::Env(EnvId::Aux, EnvParam::Amount),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Velocity",
                        &mut layer.aux_envelope.velocity,
                        0.0..=1.0,
                        0.0,
                        ParamId::Env(EnvId::Aux, EnvParam::Velocity),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Delay".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.aux_envelope.delay,
                        0.0..=5.0,
                        0.0,
                        ParamId::Env(EnvId::Aux, EnvParam::Delay),
                        engine,
                    );
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(CONTROL_CELL_W, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), KNOB_SIZE),
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                            |ui| {
                                let font_size =
                                    ui.style().text_styles[&egui::TextStyle::Button].size - 1.0;
                                if ui
                                    .add(
                                        egui::Button::selectable(
                                            layer.aux_envelope.repeat,
                                            egui::RichText::new("Repeat").size(font_size),
                                        )
                                        .frame_when_inactive(true)
                                        .truncate(),
                                    )
                                    .clicked()
                                {
                                    layer.aux_envelope.repeat = !layer.aux_envelope.repeat;
                                    apply_param(
                                        layer,
                                        engine,
                                        ParamId::AuxEnv(AuxEnvParam::Loop),
                                        if layer.aux_envelope.repeat { 1.0 } else { 0.0 },
                                    );
                                }
                            },
                        );
                    },
                );
                aux_destination_cell(ui, layer, engine);
                ui.end_row();

                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Attack".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.aux_envelope.attack,
                        MIN_TIME_SECONDS..=ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                        DEFAULT_ATTACK_SECONDS,
                        ParamId::Env(EnvId::Aux, EnvParam::Attack),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Decay".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.aux_envelope.decay,
                        MIN_TIME_SECONDS..=ENVELOPE_ATTACK_DECAY_MAX_SECONDS,
                        DEFAULT_DECAY_SECONDS,
                        ParamId::Env(EnvId::Aux, EnvParam::Decay),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Sustain",
                        &mut layer.aux_envelope.sustain,
                        0.0..=1.0,
                        DEFAULT_SUSTAIN_LEVEL,
                        ParamId::Env(EnvId::Aux, EnvParam::Sustain),
                        engine,
                    );
                });
                control_cell(ui, |ui| {
                    param_knob_f32_custom(
                        ui,
                        || "Release".into(),
                        format_seconds_display,
                        parse_seconds_text,
                        &mut layer.aux_envelope.release,
                        MIN_TIME_SECONDS..=ENVELOPE_RELEASE_MAX_SECONDS,
                        DEFAULT_RELEASE_SECONDS,
                        ParamId::Env(EnvId::Aux, EnvParam::Release),
                        engine,
                    );
                });
                ui.end_row();
            });
    });
}

fn aux_destination_cell(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
    ui.allocate_ui_with_layout(
        egui::vec2(DEST_CELL_W, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            ui.label(egui::RichText::new("Destination").strong());
            egui::ComboBox::from_id_salt("aux_destination")
                .width(104.0)
                .selected_text(layer.aux_envelope.destination.name())
                .show_ui(ui, |ui| {
                    for destination in ModDestination::ALL {
                        if ui
                            .selectable_value(
                                &mut layer.aux_envelope.destination,
                                destination,
                                destination.name(),
                            )
                            .clicked()
                        {
                            apply_param(
                                layer,
                                engine,
                                ParamId::AuxEnv(AuxEnvParam::Destination),
                                destination.index() as f32,
                            );
                            ui.close();
                        }
                    }
                });
        },
    );
}
