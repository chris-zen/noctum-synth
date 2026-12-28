//! The MIDI ports and the clock.

use eframe::egui;

use noctum_core::midi::clock::{MidiClockMode, MidiClockStatus, MidiTransportState};

use crate::{
    config::{MidiSettings, OwnInput},
    midi::{PortConnectionState, list_input_ports, list_output_ports, merged_port_list},
    settings::{COLUMN_HEADER_HEIGHT, SEPARATOR_WIDTH, column},
    theme,
};

/// Number of MIDI channels.
const MIDI_CHANNELS: u8 = 16;
/// Room for the names of most devices.
const OWN_INPUT_WIDTH: f32 = 160.0;

/// The ports of this machine, and which of them the app listens to.
#[derive(Default)]
pub struct MidiPorts {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// The chosen inputs that are open.
    pub connected_inputs: Vec<String>,
}

impl MidiPorts {
    pub fn query(connected_inputs: Vec<String>) -> Self {
        Self {
            inputs: list_input_ports(),
            outputs: list_output_ports(),
            connected_inputs,
        }
    }
}

/// What an instrument says of its MIDI.
#[derive(Default)]
pub struct MidiState {
    /// How its output is doing. `None` for an instrument without a MIDI output:
    /// what is about it is left out.
    pub output: Option<PortConnectionState>,
    /// What the engine makes of the clock it follows.
    pub clock: Option<MidiClockStatus>,
    /// Whether the device on the output can be told how to treat a clock, by the
    /// `clock_mode` of the output in the settings.
    pub output_clock: bool,
    /// What gives the notes their channels in place of the inputs' own, such as
    /// "Multi Mode".
    pub channels_set_by: Option<&'static str>,
}

/// `instrument` is the folder of the instrument whose output is shown. Returns
/// true when an output was chosen, or the chosen one again while it is not
/// connected: connect the one that is in the settings now, or none.
pub fn midi_panel(
    ui: &mut egui::Ui,
    width: f32,
    midi: &mut MidiSettings,
    instrument: &str,
    ports: &MidiPorts,
    state: &MidiState,
    list_height: f32,
) -> bool {
    let mut connect_output = false;
    let frame = egui::Frame::group(ui.style());
    let content_width = (width - frame.total_margin().sum().x).max(0.0);
    ui.set_width(width);
    frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(content_width);
            ui.set_max_width(content_width);
            ui.strong("MIDI");
            ui.separator();

            let (input_width, output_width) = match state.output {
                Some(_) => midi_column_widths(content_width, ui.spacing().item_spacing.x),
                None => (content_width, 0.0),
            };

            ui.horizontal_top(|ui| {
                ui.set_height(COLUMN_HEADER_HEIGHT + list_height);
                let configured_inputs: Vec<String> =
                    midi.inputs.iter().map(|entry| entry.port.clone()).collect();
                let merged_inputs = merged_port_list(&ports.inputs, &configured_inputs);
                let own_input = midi.output(instrument).own_input;

                column(
                    ui,
                    input_width,
                    "Input Devices",
                    "midi_input_list_scroll",
                    list_height,
                    |ui| {
                        if merged_inputs.is_empty() {
                            ui.label("No MIDI input devices detected.");
                        }
                        for port in &merged_inputs {
                            let selected = midi.inputs.iter().any(|entry| entry.port == *port);
                            let clock_selected =
                                midi.clock_source.as_deref() == Some(port.as_str());
                            let unavailable = selected
                                && !ports.connected_inputs.contains(port);
                            let mut clock_change = None;

                            ui.horizontal(|ui| {
                                let label = if unavailable {
                                    egui::RichText::new(port).color(theme::unavailable(ui.visuals()))
                                } else {
                                    egui::RichText::new(port)
                                };
                                if ui.selectable_label(selected, label).clicked() {
                                    if selected {
                                        midi.inputs.retain(|entry| entry.port != *port);
                                        if midi.clock_source.as_deref() == Some(port.as_str()) {
                                            midi.clock_source = None;
                                        }
                                    } else {
                                        midi.add_input(port.clone());
                                    }
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if let Some(entry) =
                                            midi.inputs.iter_mut().find(|entry| entry.port == *port)
                                        {
                                            let enabled = !unavailable;
                                            ui.add_enabled_ui(enabled, |ui| {
                                                if own_input.port() == Some(port.as_str()) {
                                                    ui.add_enabled(
                                                        false,
                                                        egui::Button::selectable(false, "Forward"),
                                                    )
                                                    .on_disabled_hover_text(
                                                        "This is the synth's own input, and nothing is sent back to it. \
                                                         To pass it on, choose another Own Input, or None",
                                                    );
                                                } else {
                                                    ui.toggle_value(&mut entry.forward, "Forward")
                                                        .on_hover_text(
                                                            "Passes what this input plays on to the MIDI output, on its channel",
                                                        );
                                                }
                                                ui.toggle_value(&mut entry.patches, "Patches").on_hover_text(
                                                    "Loads programs from this input: Bank Select and Program Change on its channel, and SysEx",
                                                );
                                                ui.toggle_value(&mut entry.control, "Control");
                                                let mut clock = clock_selected;
                                                if ui
                                                    .add_enabled(
                                                        midi.clock_mode.receives_clock(),
                                                        egui::Button::selectable(clock, "Clock"),
                                                    )
                                                    .clicked()
                                                {
                                                    clock = !clock;
                                                    clock_change = Some(clock);
                                                }
                                                ui.add_enabled_ui(
                                                    state.channels_set_by.is_none(),
                                                    |ui| {
                                                        midi_channel_picker(
                                                            ui,
                                                            port,
                                                            &mut entry.channel,
                                                        );
                                                    },
                                                )
                                                .response
                                                .on_disabled_hover_text(format!(
                                                    "{} sets the channels",
                                                    state.channels_set_by.unwrap_or_default(),
                                                ));
                                            });
                                        }
                                    },
                                );
                            });

                            match clock_change {
                                Some(true) => midi.clock_source = Some(port.clone()),
                                Some(false) if clock_selected => midi.clock_source = None,
                                _ => {}
                            }
                        }
                    },
                );

                let Some(connection) = state.output else {
                    return;
                };
                ui.separator();

                let output = midi.output(instrument);
                let configured_outputs = output.port.iter().cloned().collect::<Vec<_>>();
                let merged_outputs = merged_port_list(&ports.outputs, &configured_outputs);

                column(
                    ui,
                    output_width,
                    "Output Device",
                    "midi_output_list_scroll",
                    list_height,
                    |ui| {
                        if merged_outputs.is_empty() {
                            ui.label("No MIDI output devices detected.");
                        }
                        for port in &merged_outputs {
                            let selected = output.port.as_deref() == Some(port.as_str());
                            let unavailable = selected
                                && connection != PortConnectionState::Connected;

                            let label = if unavailable {
                                egui::RichText::new(port).color(theme::unavailable(ui.visuals()))
                            } else {
                                egui::RichText::new(port)
                            };
                            ui.horizontal(|ui| {
                                if ui.selectable_label(selected, label).clicked()
                                    && (!selected || unavailable)
                                {
                                    midi.choose_output(instrument, Some(port.clone()));
                                    connect_output = true;
                                }
                                if selected {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            midi_output_channel_picker(
                                                ui,
                                                &mut midi.output_mut(instrument).channel,
                                            );
                                        },
                                    );
                                }
                            });
                        }
                        let none_selected = output.port.is_none();
                        if ui
                            .selectable_label(none_selected, "None (disconnect)")
                            .clicked()
                            && !none_selected
                        {
                            midi.choose_output(instrument, None);
                            connect_output = true;
                        }
                    },
                );
            });

            ui.separator();

            ui.add_space(4.0);

            egui::Grid::new("midi_clock_settings")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.strong("MIDI Clock");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for mode in [
                            MidiClockMode::Off,
                            MidiClockMode::Master,
                            MidiClockMode::Slave,
                        ] {
                            if ui
                                .add(egui::Button::selectable(
                                    midi.clock_mode == mode,
                                    mode.name(),
                                ))
                                .clicked()
                            {
                                midi.clock_mode = mode;
                            }
                        }
                        ui.separator();
                        let source_enabled = midi.clock_mode.receives_clock();
                        let status_text = if midi.clock_mode == MidiClockMode::Off {
                            "Using patch BPM".to_owned()
                        } else if midi.clock_mode == MidiClockMode::Master {
                            "Sending MIDI clock".to_owned()
                        } else if source_enabled && midi.clock_source.is_none() {
                            "Select a clock source".to_owned()
                        } else if let Some(status) = state.clock {
                            if status.live && midi.clock_mode.receives_start_stop() {
                                let transport = match status.transport {
                                    MidiTransportState::Running => "Running",
                                    MidiTransportState::Stopped => "Stopped",
                                };
                                format!("Live · {:.1} BPM · {transport}", status.effective_bpm)
                            } else if status.live {
                                format!("Live · {:.1} BPM", status.effective_bpm)
                            } else if status.learned_bpm.is_some() {
                                format!("Lost · {:.1} BPM", status.effective_bpm)
                            } else {
                                "Waiting for clock".to_owned()
                            }
                        } else {
                            "Waiting for clock".to_owned()
                        };
                        ui.add(
                            egui::Label::new(egui::RichText::new(status_text).weak()).truncate(),
                        );
                    });
                    ui.end_row();

                    if state.output.is_none() {
                        return;
                    }
                    if state.output_clock {
                        ui.strong("MIDI Output Clock");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let output = midi.output_mut(instrument);
                            for mode in [
                                MidiClockMode::Off,
                                MidiClockMode::Master,
                                MidiClockMode::Slave,
                                MidiClockMode::SlaveThru,
                                MidiClockMode::SlaveNoStartStop,
                            ] {
                                let supported = mode.is_supported();
                                ui.add_enabled_ui(supported, |ui| {
                                    let response = ui.add(egui::Button::selectable(
                                        output.clock_mode == mode,
                                        mode.name(),
                                    ));
                                    if response.clicked() {
                                        output.clock_mode = mode;
                                    }
                                    if !supported {
                                        response.on_disabled_hover_text(
                                            "Future work; not supported by Daisy",
                                        );
                                    }
                                });
                            }
                        });
                        ui.end_row();
                    }

                    ui.strong("Own Input");
                    ui.horizontal(|ui| {
                        own_input_picker(ui, midi, instrument, &ports.inputs);
                        let explanation = "Where the synth's own keys and knobs come in. Nothing from there is sent back to it";
                        ui.add(
                            egui::Label::new(egui::RichText::new(explanation).weak()).truncate(),
                        );
                    });
                    ui.end_row();
                });
        });
    });
    connect_output
}

/// Picker for the input that the synth on the output has of its own, from those in
/// use and the `available` ones. One that was not in use is from then on.
fn own_input_picker(
    ui: &mut egui::Ui,
    midi: &mut MidiSettings,
    instrument: &str,
    available: &[String],
) {
    const NONE: &str = "None";
    let own_input = midi.output(instrument).own_input;
    let mut choice = None;
    let in_use: Vec<String> = midi.inputs.iter().map(|entry| entry.port.clone()).collect();
    let chosen = own_input.port().unwrap_or(NONE).to_owned();
    let is_heard = own_input.port().is_none() || in_use.contains(&chosen);
    let text = if is_heard {
        egui::RichText::new(&chosen)
    } else {
        egui::RichText::new(&chosen).color(theme::unavailable(ui.visuals()))
    };
    let picker = egui::ComboBox::from_id_salt("midi_own_input")
        .selected_text(text)
        .width(OWN_INPUT_WIDTH)
        .truncate()
        .show_ui(ui, |ui| {
            // Also chosen by a click while there is none yet, so that none is guessed.
            if ui.selectable_label(chosen == NONE, NONE).clicked() {
                choice = Some(OwnInput::None);
            }
            for port in merged_port_list(available, &in_use) {
                if ui.selectable_label(chosen == port, &port).clicked() {
                    midi.add_input(port.clone());
                    choice = Some(OwnInput::Port(port));
                }
            }
        });
    if !is_heard {
        picker
            .response
            .on_hover_text("Not one of the input devices in use, so nothing of it is heard");
    }
    if let Some(choice) = choice {
        midi.output_mut(instrument).own_input = choice;
    }
}

/// Widths of the MIDI input and output columns. Each input row carries a channel
/// picker and four toggles, so the input column takes the larger share.
fn midi_column_widths(content_width: f32, spacing: f32) -> (f32, f32) {
    const INPUT_SHARE: f32 = 0.62;
    let usable = (content_width - 2.0 * spacing - SEPARATOR_WIDTH).max(0.0);
    let input = usable * INPUT_SHARE;
    (input, usable - input)
}

/// Picker for the channel an input listens on, with an option for all of them.
fn midi_channel_picker(ui: &mut egui::Ui, port: &str, channel: &mut Option<u8>) {
    egui::ComboBox::from_id_salt(("midi_input_channel", port))
        .selected_text(midi_channel_label(*channel))
        .width(48.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(channel, None, "All");
            for index in 0..MIDI_CHANNELS {
                ui.selectable_value(channel, Some(index), (index + 1).to_string());
            }
        })
        .response
        .on_hover_text("MIDI channel this input listens on");
}

/// Picker for the MIDI channel (zero-based in `channel`) that outgoing messages use.
fn midi_output_channel_picker(ui: &mut egui::Ui, channel: &mut u8) {
    egui::ComboBox::from_id_salt("midi_output_channel")
        .selected_text((*channel + 1).to_string())
        .width(48.0)
        .show_ui(ui, |ui| {
            for index in 0..MIDI_CHANNELS {
                ui.selectable_value(channel, index, (index + 1).to_string());
            }
        })
        .response
        .on_hover_text("MIDI channel this output sends on");
}

fn midi_channel_label(channel: Option<u8>) -> String {
    match channel {
        Some(channel) => (channel + 1).to_string(),
        None => "All".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use crate::midi::MidiInputEntry;

    use super::*;

    #[test]
    fn midi_input_column_is_wider_than_the_output_column() {
        let (input, output) = midi_column_widths(1000.0, 8.0);

        assert!(input > output);
        assert!((input + output + 2.0 * 8.0 + SEPARATOR_WIDTH - 1000.0).abs() < 0.01);
        assert_eq!(midi_column_widths(10.0, 8.0), (0.0, 0.0));
    }

    #[test]
    fn input_channel_defaults_to_all_and_roundtrips() {
        let legacy: MidiInputEntry =
            serde_json::from_str(r#"{"port":"Keys","control":true}"#).unwrap();
        assert_eq!(legacy.channel, None);

        let mut entry = MidiInputEntry::new("Keys");
        entry.channel = Some(9);
        let restored: MidiInputEntry =
            serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
        assert_eq!(restored.channel, Some(9));
        assert_eq!(midi_channel_label(restored.channel), "10");
        assert_eq!(midi_channel_label(None), "All");
    }
}
