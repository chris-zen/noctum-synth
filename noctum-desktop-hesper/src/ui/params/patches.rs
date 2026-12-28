use eframe::egui;

use noctum_desktop_core::patches::bar::patch_bar;
use noctum_hesper::instrument::Program;

use crate::{
    engine::SynthEngineControl,
    patch_player::{HesperPlayer, PatchDeck},
};

/// The host's patch bar with what is Hesper's: its Init sound and Send.
pub(crate) fn patch_control_bar(
    ui: &mut egui::Ui,
    deck: &mut PatchDeck,
    player: &mut HesperPlayer<'_>,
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
    use noctum_core::VOICE_COUNT;
    use noctum_hesper::instrument::Program;

    use crate::{engine::create_synth_engine_bridge, ui::params::patches::send_program};

    #[test]
    fn a_send_to_a_port_that_is_not_there_names_it() {
        let (_audio, bridge) = create_synth_engine_bridge(VOICE_COUNT);
        let port = "No such port";
        let told = send_program(&bridge.control, &Program::default(), port).unwrap_err();
        assert!(told.contains("\"No such port\""), "{told}");
    }
}
