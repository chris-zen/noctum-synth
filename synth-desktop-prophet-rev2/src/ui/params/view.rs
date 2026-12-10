use eframe::egui;

use synth_core::dsp::FilterType;
use synth_desktop_core::computer_keyboard::ComputerKeyboard;
use synth_prophet::rev2::{LayerId, LayerPlaybackStatus, ParamId, Patch, VoiceParam};

use crate::{
    engine::{SequencerPlaybackStatus, SynthEngineControl},
    patch_store::PatchManager,
    ui::{
        params::{
            amplifier::amplifier_module,
            arpeggiator::arpeggiator_module,
            aux_envelope::auxiliary_envelope_module,
            effects::effects_module,
            filter::{filter_model_combo, filter_module},
            layers::{layer_control_bar, layer_index},
            layout::{
                ModulePanelPart, control_cell, equal_height_columns, module_panel,
                module_panel_with_header,
            },
            lfo::lfo_module,
            modulation::modulation_matrix_panel,
            monitor::Monitor,
            oscillators::{oscillators_module, source_engine_combo},
            patches::{command_row, patch_control_bar},
            state::ParamsState,
        },
        sequencer_view::SequencerViewState,
        widgets::param_knob_f32,
    },
};

const WIDE_LAYOUT_MIN_WIDTH: f32 = 860.0;
const MISC_PANEL_WIDTH: f32 = 100.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    patch: &mut Patch,
    edit_layer: &mut LayerId,
    playback_status: LayerPlaybackStatus,
    sequencer_playback: [SequencerPlaybackStatus; 2],
    sequencer_state: &mut SequencerViewState,
    engine: &SynthEngineControl,
    analysis_open: &mut bool,
    patch_mgr: &mut PatchManager,
    filter_type: &mut FilterType,
    midi_output_port: Option<&str>,
    monitor: &mut Monitor,
    keyboard: &mut ComputerKeyboard,
) {
    command_row(ui, engine, analysis_open, state, monitor, keyboard);

    ui.add_space(6.0);

    patch_control_bar(
        ui,
        engine,
        patch,
        edit_layer,
        patch_mgr,
        midi_output_port,
        monitor.synth_muted(),
    );

    ui.add_space(8.0);

    layer_control_bar(ui, patch, edit_layer, playback_status, engine);

    ui.add_space(8.0);

    crate::ui::sequencer_view::sequencer_control_bar(
        ui,
        sequencer_state,
        patch,
        *edit_layer,
        engine,
        sequencer_playback[layer_index(*edit_layer)],
    );

    ui.add_space(8.0);

    ui.spacing_mut().scroll.fade.strength = 0.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let layer = patch.layer_mut(*edit_layer);
            let mut source_engine = state.source_engine;
            let mut blep_method = state.blep_method;
            let mut measured_bank = state.measured_bank;
            module_panel_with_header(ui, "Oscillators", 0.0, |part, ui| match part {
                ModulePanelPart::HeaderRight => {
                    source_engine_combo(
                        ui,
                        &mut source_engine,
                        &mut blep_method,
                        &mut measured_bank,
                        engine,
                    );
                }
                ModulePanelPart::Contents => oscillators_module(ui, layer, engine),
            });
            state.source_engine = source_engine;
            state.blep_method = blep_method;
            state.measured_bank = measured_bank;

            ui.add_space(8.0);

            if ui.available_width() >= WIDE_LAYOUT_MIN_WIDTH {
                equal_height_columns(ui, "filter_amp_row", 2, |columns, min_height| {
                    let filter_h = module_panel_with_header(
                        &mut columns[0],
                        "Low-Pass Filter",
                        min_height,
                        |part, ui| match part {
                            ModulePanelPart::HeaderRight => {
                                filter_model_combo(ui, filter_type, engine)
                            }
                            ModulePanelPart::Contents => filter_module(ui, layer, engine),
                        },
                    );
                    let amp_h = module_panel_with_header(
                        &mut columns[1],
                        "Amplifier",
                        min_height,
                        |part, ui| {
                            if matches!(part, ModulePanelPart::Contents) {
                                amplifier_module(ui, layer, engine);
                            }
                        },
                    );
                    filter_h.max(amp_h)
                });
            } else {
                module_panel_with_header(ui, "Low-Pass Filter", 0.0, |part, ui| match part {
                    ModulePanelPart::HeaderRight => filter_model_combo(ui, filter_type, engine),
                    ModulePanelPart::Contents => filter_module(ui, layer, engine),
                });
                ui.add_space(8.0);
                module_panel(ui, "Amplifier", |ui| {
                    amplifier_module(ui, layer, engine);
                });
            }

            ui.add_space(8.0);

            equal_height_columns(ui, "lfo_aux_row", 2, |columns, min_height| {
                let lfo_h = module_panel_with_header(
                    &mut columns[0],
                    "Low Frequency Oscillators",
                    min_height,
                    |part, ui| {
                        if matches!(part, ModulePanelPart::Contents) {
                            lfo_module(ui, state, layer, engine);
                        }
                    },
                );
                let aux_h = module_panel_with_header(
                    &mut columns[1],
                    "Auxiliary Envelope",
                    min_height,
                    |part, ui| {
                        if matches!(part, ModulePanelPart::Contents) {
                            auxiliary_envelope_module(ui, layer, engine);
                        }
                    },
                );
                lfo_h.max(aux_h)
            });

            ui.add_space(8.0);

            modulation_matrix_panel(ui, state, layer, engine);

            ui.add_space(8.0);

            {
                let row_id = ui.id().with(("equal_height_row", "effects_misc_row"));
                let min_height = ui
                    .ctx()
                    .memory(|mem| mem.data.get_temp::<f32>(row_id))
                    .unwrap_or(0.0);
                let mut measured_height = 0.0_f32;

                ui.horizontal_top(|ui| {
                    let spacing = ui.spacing().item_spacing.x;
                    let effects_width =
                        (ui.available_width() - MISC_PANEL_WIDTH - spacing).max(0.0);

                    ui.allocate_ui_with_layout(
                        egui::vec2(effects_width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(effects_width);
                            measured_height = measured_height.max(module_panel_with_header(
                                ui,
                                "Effects",
                                min_height,
                                |part, ui| {
                                    if matches!(part, ModulePanelPart::Contents) {
                                        effects_module(ui, state, layer, engine);
                                    }
                                },
                            ));
                        },
                    );

                    ui.allocate_ui_with_layout(
                        egui::vec2(MISC_PANEL_WIDTH, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(MISC_PANEL_WIDTH);
                            measured_height = measured_height.max(module_panel_with_header(
                                ui,
                                "Misc",
                                min_height,
                                |part, ui| {
                                    if matches!(part, ModulePanelPart::Contents) {
                                        ui.horizontal(|ui| {
                                            control_cell(ui, |ui| {
                                                param_knob_f32(
                                                    ui,
                                                    "Bend Range",
                                                    &mut layer.pitch_bend_range,
                                                    0.0..=12.0,
                                                    2.0,
                                                    ParamId::Voice(VoiceParam::PitchBendRange),
                                                    engine,
                                                );
                                            });
                                        });
                                    }
                                },
                            ));
                        },
                    );
                });

                ui.ctx()
                    .memory_mut(|mem| mem.data.insert_temp(row_id, measured_height.ceil()));
            }

            ui.add_space(8.0);

            module_panel(ui, "Arpeggiator", |ui| {
                arpeggiator_module(ui, layer, engine);
            });

            ui.add_space(8.0);
        });
}
