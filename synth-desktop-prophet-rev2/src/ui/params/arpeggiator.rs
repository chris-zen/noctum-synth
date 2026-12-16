use eframe::egui;

use synth_core::{ArpMode, ArpSustainMode};
use synth_prophet::rev2::{ArpParam, LayerPatch, ParamId};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::layout::{
            CONTROL_CELL_H, CONTROL_CELL_W, CONTROL_GAP, apply_param, control_cell, control_rows,
            fixed_panel_scroll,
        },
        widgets::{param_knob_discrete, param_toggle_sized},
    },
};

pub(crate) fn arpeggiator_module(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    single_row: bool,
) {
    let combo_w = 120.0;
    let toggle_w = 46.0;
    let toggle_h = 22.0;
    let toggle_size = egui::vec2(toggle_w, toggle_h);
    let toggle_wide_size = egui::vec2(combo_w, toggle_h);
    let width = 2.0 * CONTROL_CELL_W + combo_w + 2.0 * CONTROL_GAP;
    let width = if single_row {
        2.0 * width + CONTROL_GAP
    } else {
        width
    };

    fixed_panel_scroll(ui, "arp_scroll", width, |ui| {
        control_rows(ui, single_row, |ui, row| {
            if row == 0 {
                control_cell(ui, |ui| {
                    param_toggle_sized(
                        ui,
                        toggle_size,
                        "On",
                        &mut layer.arp.enabled,
                        ParamId::Arp(ArpParam::Enabled),
                        engine,
                    );
                });

                control_cell(ui, |ui| {
                    param_knob_one_based(
                        ui,
                        "Range",
                        &mut layer.arp.range,
                        ParamId::Arp(ArpParam::Range),
                        engine,
                    );
                });

                ui.allocate_ui_with_layout(
                    egui::vec2(combo_w, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        arp_mode_combo(ui, layer, engine);
                        arp_sustain_combo(ui, layer, engine);
                    },
                );
            } else {
                control_cell(ui, |ui| {
                    param_toggle_sized(
                        ui,
                        toggle_size,
                        "Hold",
                        &mut layer.arp.hold,
                        ParamId::Arp(ArpParam::Hold),
                        engine,
                    );
                });

                control_cell(ui, |ui| {
                    param_knob_one_based(
                        ui,
                        "Repeats",
                        &mut layer.arp.repeats,
                        ParamId::Arp(ArpParam::Repeats),
                        engine,
                    );
                });

                ui.allocate_ui_with_layout(
                    egui::vec2(combo_w, CONTROL_CELL_H),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        param_toggle_sized(
                            ui,
                            toggle_wide_size,
                            "Relatch",
                            &mut layer.arp.relatch,
                            ParamId::Arp(ArpParam::Relatch),
                            engine,
                        );
                        param_toggle_sized(
                            ui,
                            toggle_wide_size,
                            "Beat Sync",
                            &mut layer.arp.beat_sync,
                            ParamId::Arp(ArpParam::BeatSync),
                            engine,
                        );
                    },
                );
            }
        });
    });
}

fn arp_mode_combo(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
    let label_text = match layer.arp.mode {
        ArpMode::Up => "Up",
        ArpMode::Down => "Down",
        ArpMode::UpDown => "Up Down",
        ArpMode::Random => "Random",
        ArpMode::Assign => "Assign",
    };
    egui::ComboBox::from_id_salt("arp_mode")
        .width(ui.available_width())
        .selected_text(label_text)
        .show_ui(ui, |ui| {
            for mode in ArpMode::ALL {
                let name = match mode {
                    ArpMode::Up => "Up",
                    ArpMode::Down => "Down",
                    ArpMode::UpDown => "Up Down",
                    ArpMode::Random => "Random",
                    ArpMode::Assign => "Assign",
                };
                if ui
                    .selectable_value(&mut layer.arp.mode, mode, name)
                    .clicked()
                {
                    apply_param(
                        layer,
                        engine,
                        ParamId::Arp(ArpParam::Mode),
                        mode.index() as f32,
                    );
                    ui.close();
                }
            }
        });
}

fn arp_sustain_combo(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
    let label_text = match layer.arp.sustain_mode {
        ArpSustainMode::ArpHold => "Arp Hold",
        ArpSustainMode::ArpHoldMom => "Arp Hold Mom",
        ArpSustainMode::Sustain => "Sustain",
    };
    egui::ComboBox::from_id_salt("arp_sustain")
        .width(ui.available_width())
        .selected_text(label_text)
        .show_ui(ui, |ui| {
            for (mode, label, value) in [
                (ArpSustainMode::ArpHold, "Arp Hold", 0.0),
                (ArpSustainMode::Sustain, "Sustain", 1.0),
                (ArpSustainMode::ArpHoldMom, "Arp Hold Mom", 2.0),
            ] {
                if ui
                    .selectable_value(&mut layer.arp.sustain_mode, mode, label)
                    .clicked()
                {
                    apply_param(layer, engine, ParamId::Arp(ArpParam::SustainMode), value);
                    ui.close();
                }
            }
        });
}

fn param_knob_one_based(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut u8,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let mut index = value.saturating_sub(1) as usize;
    param_knob_discrete(ui, label, &mut index, &["1", "2", "3"], 0, param, engine);
    *value = index as u8 + 1;
}
