use eframe::egui;

use noctum_core::dsp::FilterType;
use noctum_desktop_core::{
    layout::{
        ClosingModule, ModulePanelPart, closing_row, control_cell, equal_height_columns,
        module_pair, module_panel_with_header,
    },
    sequencer::{PatternView, sequencer_control_bar},
};
use noctum_hesper::instrument::{LayerId, LayerPatch, LayerPlaybackStatus, ParamId, VoiceParam};

use crate::{
    engine::{SequencerPlaybackStatus, SynthEngineControl},
    patch_player::{HesperPlayer, PatchDeck},
    ui::{
        params::{
            amplifier::amplifier_module,
            arpeggiator::arpeggiator_module,
            aux_envelope::auxiliary_envelope_module,
            effects::effects_module,
            filter::{filter_model_combo, filter_module},
            layers::{layer_control_bar, layer_index},
            lfo::lfo_module,
            modulation::modulation_matrix_panel,
            oscillators::{oscillators_module, source_engine_combo},
            patches::patch_control_bar,
            state::ParamsState,
        },
        sequencer::HesperSequencer,
        widgets::param_knob_f32,
    },
};

const MISC_PANEL_WIDTH: f32 = 100.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    deck: &mut PatchDeck,
    edit_layer: &mut LayerId,
    playback_status: LayerPlaybackStatus,
    sequencer_playback: [SequencerPlaybackStatus; 2],
    pattern_view: &mut PatternView,
    engine: &SynthEngineControl,
    filter_type: &mut FilterType,
    midi_output_port: Option<&str>,
    muted: bool,
) {
    let mut player = HesperPlayer {
        engine,
        edit_layer: &mut *edit_layer,
        muted,
    };
    patch_control_bar(ui, deck, &mut player, midi_output_port);
    deck.show_dialogs(ui.ctx());
    let patch = &mut deck.patch;

    ui.add_space(8.0);

    layer_control_bar(ui, patch, edit_layer, playback_status, engine);

    ui.add_space(8.0);

    let mut sequencer = HesperSequencer::new(patch, engine, sequencer_playback).muted(muted);
    sequencer_control_bar(ui, pattern_view, &mut sequencer, layer_index(*edit_layer));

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

            module_pair(
                ui,
                "filter_amp_row",
                ["Low-Pass Filter", "Amplifier"],
                |module, part, ui| match (module, part) {
                    (0, ModulePanelPart::HeaderRight) => {
                        filter_model_combo(ui, filter_type, engine)
                    }
                    (0, ModulePanelPart::Contents) => filter_module(ui, layer, engine),
                    (_, ModulePanelPart::Contents) => amplifier_module(ui, layer, engine),
                    _ => {}
                },
            );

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

            closing_row(
                ui,
                "Misc",
                MISC_PANEL_WIDTH,
                |module, ui, single_row| match module {
                    ClosingModule::Arpeggiator => {
                        arpeggiator_module(ui, layer, engine, single_row);
                    }
                    ClosingModule::Effects => {
                        effects_module(ui, state, layer, engine, single_row);
                    }
                    ClosingModule::Last => misc_module(ui, layer, engine),
                },
            );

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
