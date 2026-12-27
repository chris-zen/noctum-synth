//! Audio device and MIDI input choices.

use eframe::egui;

use synth_core::midi::clock::MidiClockMode;
use synth_desktop_core::{
    audio,
    config::DesktopSettings,
    midi::{MidiInputEntry, PortConnectionState, merged_port_list},
};

const SAMPLE_RATES: [Option<u32>; 4] = [None, Some(44_100), Some(48_000), Some(96_000)];

/// What [`audio_settings`] offers; listed once when the settings open, as
/// asking the system for its devices is slow.
pub struct Devices {
    outputs: Vec<String>,
    /// The channel count of the output last asked about, by its name.
    channels: Option<(String, Option<u16>)>,
    pub midi_inputs: Vec<String>,
}

impl Devices {
    pub fn list() -> Self {
        Self {
            outputs: audio::list_output_devices(),
            channels: None,
            midi_inputs: synth_desktop_core::midi::list_input_ports(),
        }
    }

    /// Asks the system only when the output changes, not on every frame.
    fn channel_count(&mut self, device: &str) -> Option<u16> {
        match &self.channels {
            Some((name, count)) if name == device => *count,
            _ => {
                let count = audio::output_channel_count(device);
                self.channels = Some((device.to_owned(), count));
                count
            }
        }
    }
}

/// Returns whether the audio choices changed and have to be applied.
pub fn audio_settings(
    ui: &mut egui::Ui,
    desktop: &mut DesktopSettings,
    devices: &mut Devices,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Output");
        let selected = desktop.audio_device.clone();
        egui::ComboBox::from_id_salt("output_device")
            .selected_text(selected.as_deref().unwrap_or("System default"))
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut desktop.audio_device, None, "System default")
                    .changed();
                for device in &devices.outputs {
                    changed |= ui
                        .selectable_value(&mut desktop.audio_device, Some(device.clone()), device)
                        .changed();
                }
            });
        let channels = desktop
            .audio_device
            .as_deref()
            .and_then(|device| devices.channel_count(device));
        if let Some(channels) = channels.filter(|channels| *channels > 2) {
            let mut pair = desktop.output_pair();
            egui::ComboBox::from_id_salt("output_pair")
                .selected_text(audio::channel_pair_label(pair, channels))
                .show_ui(ui, |ui| {
                    for choice in 0..audio::channel_pair_count(channels) {
                        let label = audio::channel_pair_label(choice, channels);
                        if ui.selectable_value(&mut pair, choice, label).changed() {
                            desktop.set_output_pair(choice);
                            changed = true;
                        }
                    }
                });
        }
        ui.label("Sample rate");
        let rate_label = |rate: Option<u32>| match rate {
            Some(rate) => format!("{rate} Hz"),
            None => "Device default".to_owned(),
        };
        egui::ComboBox::from_id_salt("sample_rate")
            .selected_text(rate_label(desktop.sample_rate))
            .show_ui(ui, |ui| {
                for rate in SAMPLE_RATES {
                    changed |= ui
                        .selectable_value(&mut desktop.sample_rate, rate, rate_label(rate))
                        .changed();
                }
            });
    });
    changed
}

/// A checkbox per input port. Returns whether the choice changed.
pub fn midi_settings(
    ui: &mut egui::Ui,
    inputs: &mut Vec<MidiInputEntry>,
    devices: &Devices,
    state: impl Fn(&str) -> PortConnectionState,
) -> bool {
    let mut changed = false;
    let configured: Vec<String> = inputs.iter().map(|entry| entry.port.clone()).collect();
    ui.horizontal_wrapped(|ui| {
        ui.label("MIDI inputs");
        for port in merged_port_list(&devices.midi_inputs, &configured) {
            let mut on = configured.contains(&port);
            let mut label = port.clone();
            if on && state(&port) != PortConnectionState::Connected {
                label.push_str(" (not connected)");
            }
            if ui.checkbox(&mut on, label).changed() {
                if on {
                    inputs.push(MidiInputEntry::new(port));
                } else {
                    inputs.retain(|entry| entry.port != port);
                }
                changed = true;
            }
        }
    });
    changed
}

/// Whether the tempo follows MIDI clock, and the input it comes from. Returns
/// whether either changed.
pub fn clock_settings(
    ui: &mut egui::Ui,
    mode: &mut MidiClockMode,
    source: &mut Option<String>,
    inputs: &[MidiInputEntry],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("MIDI clock");
        for choice in [MidiClockMode::Off, MidiClockMode::Slave] {
            changed |= ui.selectable_value(mode, choice, choice.name()).changed();
        }
        ui.label("from");
        ui.add_enabled_ui(mode.receives_clock(), |ui| {
            egui::ComboBox::from_id_salt("clock_source")
                .selected_text(source.as_deref().unwrap_or("no input"))
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(source, None, "no input").changed();
                    for entry in inputs {
                        changed |= ui
                            .selectable_value(source, Some(entry.port.clone()), &entry.port)
                            .changed();
                    }
                });
        });
    });
    changed
}
