//! The sequencer tab, and the bar with tempo and transport that the parameters
//! tab shows too.

use eframe::egui;

use synth_core::{ClockDivision, midi::clock::MidiClockMode};
use synth_prophet::rev2::{
    LayerId, LayerParam, LayerPlaybackStatus, ParamId, Program, sequencer::convert::rev2_sequence,
};

use crate::{
    engine::{SequencerPlaybackStatus, SynthEngineControl},
    ui::{
        params::{layer_control_bar, layer_index},
        pattern_view::PatternView,
    },
};

const TRANSPORT_BUTTON_WIDTH: f32 = 72.0;
const SECTION_LABEL_WIDTH: f32 = 72.0;

pub fn show(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    patch: &mut Program,
    edit_layer: &mut LayerId,
    engine: &SynthEngineControl,
    layer_playback: LayerPlaybackStatus,
    playback: [SequencerPlaybackStatus; 2],
    muted: bool,
) {
    layer_control_bar(ui, patch, edit_layer, layer_playback, engine);
    ui.add_space(8.0);
    let playback = playback[layer_index(*edit_layer)];
    sequencer_control_bar(ui, view, patch, *edit_layer, engine, playback);
    ui.add_space(8.0);
    view.show(ui, patch, *edit_layer, engine, playback, muted);
}

pub(crate) fn sequencer_control_bar(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    patch: &mut Program,
    layer: LayerId,
    engine: &SynthEngineControl,
    playback: SequencerPlaybackStatus,
) {
    let available_width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            // Both margins and both borders, so the bars line up on the right.
            ui.set_min_width((available_width - 22.0).max(0.0));
            ui.horizontal_wrapped(|ui| {
                section_label(ui, "Sequencer", ui.spacing().interact_size.y);
                ui.separator();
                tempo(ui, patch, layer, engine);
                arpeggiator_division(ui, patch, layer, engine);
                ui.separator();
                let label = if playback.running { "Stop" } else { "Play" };
                let button =
                    egui::Button::new(label).min_size(egui::vec2(TRANSPORT_BUTTON_WIDTH, 0.0));
                if ui.add(button).clicked() {
                    play_or_stop(patch, layer, engine, playback);
                }
                view.record_button(ui, patch, layer, engine, playback);
                if engine.midi_output_connected() {
                    let division = patch.layer(layer).clock_divide;
                    let (_, misfit) = rev2_sequence(patch.patterns.layer(layer), division);
                    if let Some(misfit) = misfit {
                        ui.separator();
                        ui.colored_label(ui.visuals().warn_fg_color, "Pattern not sent to MIDI")
                            .on_hover_text(format!(
                                "A Prophet Rev2 cannot play it exactly: {}",
                                misfit.reason()
                            ));
                    }
                }
            });
        });
}

/// Starts the sequencers of the audible layers, or stops them.
pub fn play_or_stop(
    patch: &Program,
    layer: LayerId,
    engine: &SynthEngineControl,
    playback: SequencerPlaybackStatus,
) {
    engine.set_patch_sequencers_running(patch.mode, layer, !playback.running);
}

/// Removes the space bar from `input` before egui sees it, so that it does not
/// also press the focused button. Returns whether it was pressed.
pub fn take_play_key(input: &mut egui::RawInput) -> bool {
    let mut pressed = false;
    input.events.retain(|event| match event {
        egui::Event::Text(text) => text != " ",
        egui::Event::Key {
            key: egui::Key::Space,
            pressed: true,
            repeat,
            modifiers,
            ..
        } if modifiers.is_none() => {
            pressed |= !repeat;
            false
        }
        _ => true,
    });
    pressed
}

fn tempo(ui: &mut egui::Ui, patch: &mut Program, layer: LayerId, engine: &SynthEngineControl) {
    ui.label("BPM");
    let clock_status = engine.clock_status_for_ui();
    let slave = clock_status.is_some_and(|status| {
        matches!(
            status.configured_mode,
            MidiClockMode::Slave | MidiClockMode::SlaveNoStartStop
        )
    });
    let layer_bpm = patch.layer(layer).bpm;
    let mut bpm = if slave {
        clock_status.map_or(layer_bpm, |status| status.effective_bpm)
    } else {
        layer_bpm
    };
    let bpm_response = ui.add_enabled(
        !slave,
        egui::DragValue::new(&mut bpm)
            .range(30.0..=250.0)
            .speed(0.5)
            .fixed_decimals(0),
    );
    if !slave && bpm_response.changed() {
        let param = ParamId::Layer(LayerParam::Bpm);
        patch.layer_mut(layer).set_param(param, bpm);
        engine.set_param(param, bpm);
    }
    bpm_response.on_hover_text(if slave {
        "Effective BPM estimated from MIDI clock; switch MIDI Clock away from Slave to edit"
    } else {
        "Beats per minute (30–250)"
    });
}

fn arpeggiator_division(
    ui: &mut egui::Ui,
    patch: &mut Program,
    layer: LayerId,
    engine: &SynthEngineControl,
) {
    let help = "Steps of the arpeggiator. Each row of a pattern has its own rate";
    ui.label("Arp Div").on_hover_text(help);
    let current = patch.layer(layer).clock_divide;
    egui::ComboBox::from_id_salt("sequencer_bar_clock_divide")
        .width(72.0)
        .selected_text(current.name())
        .show_ui(ui, |ui| {
            for division in ClockDivision::ALL {
                if ui
                    .selectable_label(current == division, division.name())
                    .clicked()
                {
                    let param = ParamId::Layer(LayerParam::ClockDivide);
                    let value = division.index() as f32;
                    patch.layer_mut(layer).set_param(param, value);
                    engine.set_param(param, value);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(help);
}

fn section_label(ui: &mut egui::Ui, label: &str, height: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(SECTION_LABEL_WIDTH, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.strong(label);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_space_bar_is_taken_from_the_input_once() {
        let space = |repeat| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: egui::Modifiers::NONE,
        };
        let letter = egui::Event::Text("a".to_owned());
        let mut input = egui::RawInput {
            events: vec![
                space(false),
                egui::Event::Text(" ".to_owned()),
                letter.clone(),
            ],
            ..Default::default()
        };
        assert!(take_play_key(&mut input));
        assert_eq!(input.events, [letter]);

        input.events = vec![space(true)];
        assert!(!take_play_key(&mut input));
        assert!(input.events.is_empty());
    }
}
