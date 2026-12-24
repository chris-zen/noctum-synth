use eframe::egui;

use synth_core::dsp::FilterType;
use synth_desktop_core::computer_keyboard::ComputerKeyboard;
use synth_prophet::rev2::{LayerId, LayerPatch, LayerPlaybackStatus, ParamId, Patch, VoiceParam};

use crate::{
    engine::{SequencerPlaybackStatus, SynthEngineControl},
    history::History,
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
                ModulePanelPart, control_cell, equal_height_columns, equal_height_row,
                module_panel, module_panel_with_header, module_panel_with_width,
            },
            lfo::lfo_module,
            modulation::modulation_matrix_panel,
            monitor::Monitor,
            oscillators::{oscillators_module, source_engine_combo},
            patch_browser::{LivePatch, PatchBrowser},
            patches::{command_row, patch_control_bar},
            state::ParamsState,
        },
        sequencer_view::SequencerViewState,
        widgets::param_knob_f32,
    },
};

const WIDE_LAYOUT_MIN_WIDTH: f32 = 860.0;
const ARP_PANEL_WIDTH: f32 = 260.0;
const MISC_PANEL_WIDTH: f32 = 100.0;
/// Room for Arpeggiator, Effects (as wide as Arpeggiator) and Misc on one row.
const ARP_EFFECTS_MISC_MIN_WIDTH: f32 = 2.0 * ARP_PANEL_WIDTH + MISC_PANEL_WIDTH + 16.0;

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
    history: &mut History,
    history_open: &mut bool,
    browser: &mut PatchBrowser,
) {
    command_row(ui, engine, analysis_open, state, monitor, keyboard);

    ui.add_space(6.0);

    let mut live = LivePatch {
        patch: &mut *patch,
        edit_layer: &mut *edit_layer,
        patch_mgr,
        engine,
        history,
        muted: monitor.synth_muted(),
    };
    patch_control_bar(ui, &mut live, browser, midi_output_port, history_open);
    browser.show_dialogs(ui.ctx(), &mut live);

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

            if ui.available_width() >= ARP_EFFECTS_MISC_MIN_WIDTH {
                equal_height_row(ui, "arp_effects_misc_row", |ui, min_height| {
                    let spacing = ui.spacing().item_spacing.x;
                    let effects_width =
                        ui.available_width() - ARP_PANEL_WIDTH - MISC_PANEL_WIDTH - 2.0 * spacing;

                    let arp_h = module_panel_with_width(
                        ui,
                        ARP_PANEL_WIDTH,
                        "Arpeggiator",
                        min_height,
                        |ui| arpeggiator_module(ui, layer, engine, false),
                    );
                    let effects_h =
                        module_panel_with_width(ui, effects_width, "Effects", min_height, |ui| {
                            effects_module(ui, state, layer, engine, false);
                        });
                    let misc_h =
                        module_panel_with_width(ui, MISC_PANEL_WIDTH, "Misc", min_height, |ui| {
                            misc_module(ui, layer, engine)
                        });
                    arp_h.max(effects_h).max(misc_h)
                });
            } else {
                module_panel(ui, "Arpeggiator", |ui| {
                    arpeggiator_module(ui, layer, engine, true);
                });
                ui.add_space(8.0);
                module_panel(ui, "Effects", |ui| {
                    effects_module(ui, state, layer, engine, true);
                });
                ui.add_space(8.0);
                module_panel(ui, "Misc", |ui| misc_module(ui, layer, engine));
            }

            ui.add_space(8.0);
        });
}

fn misc_module(ui: &mut egui::Ui, layer: &mut LayerPatch, engine: &SynthEngineControl) {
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
