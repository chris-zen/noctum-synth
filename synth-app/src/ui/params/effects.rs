use eframe::egui;

use synth_core::{
    EffectType,
    prophet_rev2::{EffectParam, LayerPatch, ParamId},
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::{
            layout::{CONTROL_CELL_H, control_cell, fixed_panel_scroll},
            state::ParamsState,
        },
        widgets::{param_knob_f32, param_toggle},
    },
};

const EFFECTS_PANEL_WIDTH: f32 = 560.0;

pub(crate) fn effects_module(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "effects_scroll", EFFECTS_PANEL_WIDTH, |ui| {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(70.0, CONTROL_CELL_H),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.add_space(18.0);
                    param_toggle(
                        ui,
                        "On",
                        &mut layer.effects.enabled,
                        ParamId::Effect(EffectParam::Enabled),
                        engine,
                    );
                },
            );

            ui.add_space(8.0);
            effect_type_selector(ui, state, layer, engine);
            ui.add_space(8.0);

            control_cell(ui, |ui| {
                param_knob_f32(
                    ui,
                    "Mix",
                    &mut layer.effects.mix,
                    0.0..=1.0,
                    0.0,
                    ParamId::Effect(EffectParam::Mix),
                    engine,
                );
            });

            let (param1_label, param2_label) = effect_param_labels(layer.effects.effect_type);
            control_cell(ui, |ui| {
                param_knob_f32(
                    ui,
                    param1_label,
                    &mut layer.effects.param1,
                    0.0..=1.0,
                    0.25,
                    ParamId::Effect(EffectParam::Param1),
                    engine,
                );
            });
            control_cell(ui, |ui| {
                param_knob_f32(
                    ui,
                    param2_label,
                    &mut layer.effects.param2,
                    0.0..=1.0,
                    0.25,
                    ParamId::Effect(EffectParam::Param2),
                    engine,
                );
            });

            if layer.effects.effect_type.is_delay() {
                ui.allocate_ui_with_layout(
                    egui::vec2(74.0, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.add_space(18.0);
                        param_toggle(
                            ui,
                            "Clk Sync",
                            &mut layer.effects.clock_sync,
                            ParamId::Effect(EffectParam::ClockSync),
                            engine,
                        );
                    },
                );
            }
        });
    });
    state.store_active_effect_params(layer);
}

fn effect_type_selector(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(182.0, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.add_space(4.0);
            egui::ComboBox::from_id_salt("effect_type")
                .width(172.0)
                .selected_text(layer.effects.effect_type.name())
                .show_ui(ui, |ui| {
                    for effect in EffectType::ALL {
                        let index = effect.index();
                        if ui
                            .selectable_label(layer.effects.effect_type == effect, effect.name())
                            .clicked()
                        {
                            state.select_effect(layer, engine, index);
                            ui.close();
                        }
                    }
                });
            ui.add_space(4.0);
            ui.label("Type");
        },
    );
}

fn effect_param_labels(effect: EffectType) -> (&'static str, &'static str) {
    match effect {
        EffectType::DelayMono | EffectType::DdlStereo | EffectType::BucketBrigadeDelay => {
            ("Delay", "Feedback")
        }
        EffectType::Chorus
        | EffectType::PhaserHigh
        | EffectType::PhaserLow
        | EffectType::PhaserMst
        | EffectType::Flanger1
        | EffectType::Flanger2 => ("Rate", "Depth"),
        EffectType::Reverb => ("Time", "Color"),
        EffectType::RingMod => ("Tuning", "Tracking"),
        EffectType::Distortion => ("Gain", "Tone"),
        EffectType::HighPassFilter => ("Cutoff", "Res"),
    }
}
