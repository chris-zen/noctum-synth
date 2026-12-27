use eframe::egui;

use synth_desktop_core::{
    computer_keyboard::ComputerKeyboard,
    patches::bar::patch_bar,
    widgets::master::{MASTER_KNOB_SIZE, MASTER_KNOB_STROKE},
};
use synth_prophet::rev2::Program;

use crate::{
    engine::SynthEngineControl,
    patch_player::{PatchDeck, Rev2Player},
    ui::{
        params::{
            keyboard::keyboard_selector,
            monitor::{Monitor, monitor_selector},
            state::ParamsState,
        },
        widgets::master_volume,
    },
};

pub(crate) fn command_row(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    analysis_open: &mut bool,
    state: &mut ParamsState,
    monitor: &mut Monitor,
    keyboard: &mut ComputerKeyboard,
) {
    let row_height = ui
        .spacing()
        .interact_size
        .y
        .max(MASTER_KNOB_SIZE + MASTER_KNOB_STROKE * 2.0);
    const MASTER_CLUSTER_WIDTH: f32 = 265.0;

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row_height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if ui.button("Analysis").clicked() {
                *analysis_open = !*analysis_open;
            }

            ui.separator();

            if ui.button("Stop All").clicked() {
                engine.all_notes_off();
            }

            ui.separator();

            keyboard_selector(ui, keyboard);

            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space((ui.available_width() - MASTER_CLUSTER_WIDTH).max(0.0));
            ui.allocate_ui_with_layout(
                egui::vec2(MASTER_CLUSTER_WIDTH, row_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    let mut displayed_volume = state.master_volume;
                    let volume_before_edit = displayed_volume;
                    let muted = monitor.synth_muted();
                    master_volume(ui, &mut displayed_volume, engine, !muted);
                    if muted {
                        if (displayed_volume - volume_before_edit).abs() > f32::EPSILON {
                            state.master_volume = displayed_volume;
                            engine.set_master_volume_audio_only(0.0);
                        }
                    } else {
                        state.master_volume = displayed_volume;
                    }

                    monitor_selector(ui, engine, monitor, state.master_volume);
                },
            );
        },
    );
}

/// The host's patch bar with what is the Rev2's: its Init sound and Send.
pub(crate) fn patch_control_bar(
    ui: &mut egui::Ui,
    deck: &mut PatchDeck,
    player: &mut Rev2Player<'_>,
    midi_output_port: Option<&str>,
) {
    patch_bar(ui, deck, player, Program::default, |ui, player, patch| {
        send_button(ui, player.engine, patch, midi_output_port)
    });
}

/// The Send button. `Some` once it was used, with why that failed.
fn send_button(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    patch: &Program,
    midi_output_port: Option<&str>,
) -> Option<Result<(), String>> {
    let row_height = ui.spacing().interact_size.y;
    let send = ui.add_enabled(
        midi_output_port.is_some(),
        egui::Button::new("Send").min_size(egui::vec2(0.0, row_height)),
    );
    let clicked = send.clicked();
    send.on_hover_text(if midi_output_port.is_some() {
        "Send the current program to the MIDI output as a Rev2 Program Edit Buffer"
    } else {
        "Select a MIDI output device in Settings"
    });
    let port = midi_output_port.filter(|_| clicked)?;
    Some(send_program(engine, patch, port))
}

fn send_program(engine: &SynthEngineControl, patch: &Program, port: &str) -> Result<(), String> {
    // The port may have come back since it was last tried.
    let sent = engine.send_midi_program(patch)
        || (engine.set_midi_output_port(Some(port)) && engine.send_midi_program(patch));
    sent.then_some(()).ok_or_else(|| {
        format!(
            "Could not send to the MIDI output \"{port}\". Check that it is plugged in and switched on."
        )
    })
}

#[cfg(test)]
mod tests {
    use synth_core::VOICE_COUNT;
    use synth_prophet::rev2::Program;

    use crate::{engine::create_synth_engine_bridge, ui::params::patches::send_program};

    #[test]
    fn a_send_to_a_port_that_is_not_there_names_it() {
        let (_audio, bridge) = create_synth_engine_bridge(VOICE_COUNT);
        let port = "No such port";
        let told = send_program(&bridge.control, &Program::default(), port).unwrap_err();
        assert!(told.contains("\"No such port\""), "{told}");
    }
}
