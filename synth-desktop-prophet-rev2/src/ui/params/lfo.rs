use eframe::egui;

use synth_core::dsp::{LfoWaveform, MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ};
use synth_desktop_core::{
    layout::{control_cell, fixed_panel_scroll},
    theme,
};
use synth_prophet::rev2::{
    LayerPatch, LfoParam, LfoSlot, LfoSyncDivision, ModDestination, ParamId,
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::{apply_param, state::ParamsState},
        widgets::{
            framed_selectable_sized, param_knob_discrete, param_knob_f32, param_knob_log_hz,
            param_toggle_sized,
        },
    },
};

const LFO_PANEL_WIDTH: f32 = 400.0;
const LFO_SHAPE_BUTTON_SIZE: egui::Vec2 = egui::vec2(78.0, 22.0);
const LFO_SYNC_BUTTON_SIZE: egui::Vec2 = egui::vec2(72.0, 22.0);
const LFO_INDEX_BUTTON_SIZE: egui::Vec2 = egui::vec2(34.0, 28.0);

pub(crate) fn lfo_module(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "lfo_panel_scroll", LFO_PANEL_WIDTH, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.add_space(4.0);
                for index in 0..4 {
                    let selected = state.selected_lfo == index;
                    let active = layer.lfos[index].destination != ModDestination::Off;
                    let mut button = egui::Button::selectable(selected, format!("{}", index + 1))
                        .frame_when_inactive(true);
                    if active && !selected {
                        button = button.fill(theme::active(ui.visuals()));
                    }
                    if ui.add_sized(LFO_INDEX_BUTTON_SIZE, button).clicked() {
                        state.selected_lfo = index;
                    }
                    ui.add_space(6.0);
                }
            });

            ui.add_space(16.0);

            ui.vertical(|ui| {
                lfo_shape_selector(ui, state, layer, engine);
            });

            ui.add_space(16.0);

            let index = state.selected_lfo;
            ui.vertical(|ui| {
                control_cell(ui, |ui| {
                    if layer.lfos[index].clock_sync {
                        param_knob_lfo_sync_division(
                            ui,
                            &mut layer.lfos[index].sync_division,
                            lfo_sync_division_param(index),
                            engine,
                        );
                    } else {
                        param_knob_log_hz(
                            ui,
                            "Freq",
                            &mut layer.lfos[index].rate_hz,
                            MIN_LFO_RATE_HZ,
                            MAX_LFO_RATE_HZ,
                            1.0,
                            lfo_rate_param(index),
                            engine,
                        );
                    }
                });
                ui.add_space(10.0);
                control_cell(ui, |ui| {
                    param_knob_f32(
                        ui,
                        "Amount",
                        &mut layer.lfos[index].depth,
                        0.0..=1.0,
                        0.0,
                        lfo_depth_param(index),
                        engine,
                    );
                });
            });

            ui.add_space(16.0);

            ui.vertical(|ui| {
                lfo_destination_selector(ui, state, layer, engine);
                ui.add_space(8.0);
                if framed_selectable_sized(
                    ui,
                    LFO_SYNC_BUTTON_SIZE,
                    layer.lfos[index].clock_sync,
                    "Clk Sync",
                )
                .clicked()
                {
                    layer.lfos[index].clock_sync = !layer.lfos[index].clock_sync;
                    apply_param(
                        layer,
                        engine,
                        lfo_clock_sync_param(index),
                        f32::from(layer.lfos[index].clock_sync),
                    );
                    if layer.lfos[index].clock_sync {
                        apply_param(
                            layer,
                            engine,
                            lfo_sync_division_param(index),
                            layer.lfos[index].sync_division.index() as f32,
                        );
                    } else {
                        apply_param(
                            layer,
                            engine,
                            lfo_rate_param(index),
                            layer.lfos[index].rate_hz,
                        );
                    }
                }
                param_toggle_sized(
                    ui,
                    LFO_SYNC_BUTTON_SIZE,
                    "Key Sync",
                    &mut layer.lfos[index].key_sync,
                    lfo_key_sync_param(index),
                    engine,
                );
            });
        });
    });
}

fn lfo_shape_selector(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    let index = state.selected_lfo;
    ui.label(egui::RichText::new("Shape").strong());
    ui.add_space(4.0);
    ui.vertical(|ui| {
        for (waveform, name) in ["Triangle", "Sawtooth", "Rev Saw", "Square", "Random"]
            .iter()
            .enumerate()
        {
            if framed_selectable_sized(
                ui,
                LFO_SHAPE_BUTTON_SIZE,
                layer.lfos[index].waveform.index() == waveform,
                *name,
            )
            .clicked()
            {
                layer.lfos[index].waveform = LfoWaveform::from_index(waveform);
                apply_param(layer, engine, lfo_waveform_param(index), waveform as f32);
            }
        }
    });
}

fn lfo_destination_selector(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    let index = state.selected_lfo;
    ui.label(egui::RichText::new("Destination").strong());
    egui::ComboBox::from_id_salt(("lfo_destination", index))
        .width(150.0)
        .selected_text(layer.lfos[index].destination.name())
        .show_ui(ui, |ui| {
            for destination in ModDestination::ALL {
                if ui
                    .selectable_value(
                        &mut layer.lfos[index].destination,
                        destination,
                        destination.name(),
                    )
                    .clicked()
                {
                    apply_param(
                        layer,
                        engine,
                        lfo_destination_param(index),
                        destination.index() as f32,
                    );
                    ui.close();
                }
            }
        });
}

fn lfo_rate_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Rate),
    }
}

fn lfo_depth_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Depth),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Depth),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Depth),
    }
}

fn lfo_waveform_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Waveform),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Waveform),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Waveform),
    }
}

fn lfo_destination_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Destination),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Destination),
    }
}

fn lfo_clock_sync_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync),
    }
}

fn lfo_sync_division_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision),
    }
}

fn lfo_key_sync_param(index: usize) -> ParamId {
    match index {
        0 => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::KeySync),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::KeySync),
        _ => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::KeySync),
    }
}

fn param_knob_lfo_sync_division(
    ui: &mut egui::Ui,
    division: &mut LfoSyncDivision,
    param: ParamId,
    engine: &SynthEngineControl,
) {
    let mut index = division.index();
    let names = LfoSyncDivision::ALL.map(LfoSyncDivision::name);
    param_knob_discrete(
        ui,
        "Freq",
        &mut index,
        &names,
        LfoSyncDivision::default().index(),
        param,
        engine,
    );
    *division = LfoSyncDivision::from_index(index);
}
