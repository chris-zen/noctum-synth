use eframe::egui;

use synth_core::EffectType;
use synth_prophet::rev2::{EffectParam, LayerPatch, ParamId};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::{
            layout::{
                CONTROL_CELL_H, CONTROL_CELL_W, CONTROL_GAP, control_cell, control_rows,
                fixed_panel_scroll,
            },
            state::ParamsState,
        },
        widgets::{param_knob_f32, param_toggle_sized},
    },
};

/// Holds "Clk Sync", the widest of the two toggles.
const TOGGLE_W: f32 = 62.0;
/// Spans the three knobs below it.
const TYPE_W: f32 = 3.0 * CONTROL_CELL_W + 2.0 * CONTROL_GAP;

pub(crate) fn effects_module(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    single_row: bool,
) {
    let width = TOGGLE_W + CONTROL_GAP + TYPE_W;
    let width = if single_row {
        2.0 * width + CONTROL_GAP
    } else {
        width
    };

    fixed_panel_scroll(ui, "effects_scroll", width, |ui| {
        control_rows(ui, single_row, |ui, row| {
            if row == 0 {
                toggle_cell(ui, |ui| {
                    param_toggle_sized(
                        ui,
                        egui::vec2(TOGGLE_W, 22.0),
                        "On",
                        &mut layer.effects.enabled,
                        ParamId::Effect(EffectParam::Enabled),
                        engine,
                    );
                });
                effect_type_selector(ui, state, layer, engine);
            } else {
                // Last in a single row, so that hiding it leaves no gap.
                if single_row {
                    effect_knobs(ui, layer, engine);
                }
                // Empty for the other effects, so the knobs stay put.
                toggle_cell(ui, |ui| {
                    if layer.effects.effect_type.is_delay() {
                        param_toggle_sized(
                            ui,
                            egui::vec2(TOGGLE_W, 22.0),
                            "Clk Sync",
                            &mut layer.effects.clock_sync,
                            ParamId::Effect(EffectParam::ClockSync),
                            engine,
                        );
                    }
                });
                if !single_row {
                    effect_knobs(ui, layer, engine);
                }
            }
        });
    });
    state.store_active_effect_params(layer);
}

fn toggle_cell(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(TOGGLE_W, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(TOGGLE_W, CONTROL_CELL_H));
            add_contents(ui);
        },
    );
}

fn effect_knobs(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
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
}

fn effect_type_selector(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(TYPE_W, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            egui::ComboBox::from_id_salt("effect_type")
                .width(TYPE_W)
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
