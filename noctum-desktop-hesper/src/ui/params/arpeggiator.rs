use eframe::egui;

use noctum_core::{ArpMode, ArpSustainMode};
use noctum_desktop_core::widgets::arpeggiator::{
    ArpCell, TOGGLE_SIZE, WIDE_TOGGLE_SIZE, arpeggiator_rows,
};
use noctum_hesper::instrument::{ArpParam, LayerPatch, ParamId};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::apply_param,
        widgets::{param_knob_discrete, param_toggle_sized},
    },
};

pub(crate) fn arpeggiator_module(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    single_row: bool,
) {
    arpeggiator_rows(ui, single_row, |cell, ui| match cell {
        ArpCell::On => param_toggle_sized(
            ui,
            TOGGLE_SIZE,
            "On",
            &mut layer.arp.enabled,
            ParamId::Arp(ArpParam::Enabled),
            engine,
        ),
        ArpCell::Range => param_knob_one_based(
            ui,
            "Range",
            &mut layer.arp.range,
            ParamId::Arp(ArpParam::Range),
            engine,
        ),
        ArpCell::Choices => {
            arp_mode_combo(ui, layer, engine);
            arp_sustain_combo(ui, layer, engine);
        }
        ArpCell::Hold => param_toggle_sized(
            ui,
            TOGGLE_SIZE,
            "Hold",
            &mut layer.arp.hold,
            ParamId::Arp(ArpParam::Hold),
            engine,
        ),
        ArpCell::Repeats => param_knob_one_based(
            ui,
            "Repeats",
            &mut layer.arp.repeats,
            ParamId::Arp(ArpParam::Repeats),
            engine,
        ),
        ArpCell::Switches => {
            param_toggle_sized(
                ui,
                WIDE_TOGGLE_SIZE,
                "Relatch",
                &mut layer.arp.relatch,
                ParamId::Arp(ArpParam::Relatch),
                engine,
            );
            param_toggle_sized(
                ui,
                WIDE_TOGGLE_SIZE,
                "Beat Sync",
                &mut layer.arp.beat_sync,
                ParamId::Arp(ArpParam::BeatSync),
                engine,
            );
        }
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
