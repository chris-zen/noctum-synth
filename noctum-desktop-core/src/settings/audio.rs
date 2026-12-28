//! The audio devices and the sample rate, applied with a new audio session.

use eframe::egui;

use crate::{
    audio,
    config::DesktopSettings,
    host::HostState,
    midi::merged_port_list,
    settings::{COLUMN_HEADER_HEIGHT, SEPARATOR_WIDTH, column, list},
    theme,
};

const SAMPLE_RATE_OPTIONS: [u32; 5] = [44_100, 48_000, 88_200, 96_000, 192_000];
const SAMPLE_RATE_COLUMN_WIDTH: f32 = 160.0;
const CHANNELS_LIST_WIDTH: f32 = 60.0;

/// The audio devices of this machine.
#[derive(Default)]
pub struct AudioDevices {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    /// Channels of the chosen devices, `None` while unavailable.
    pub output_channels: Option<u16>,
    pub input_channels: Option<u16>,
}

impl AudioDevices {
    pub fn query(desktop: &DesktopSettings) -> Self {
        Self {
            outputs: audio::list_output_devices(),
            inputs: audio::list_input_devices(),
            output_channels: desktop
                .audio_device
                .as_deref()
                .and_then(audio::output_channel_count),
            input_channels: desktop
                .audio_input
                .as_deref()
                .and_then(audio::input_channel_count),
        }
    }
}

/// Sets [`HostState::restart_audio`] when the choices are to be applied.
/// `instrument_waits` is whether a setting of the instrument needs a new session
/// too: Apply starts one with everything that waits.
pub fn audio_panel(
    ui: &mut egui::Ui,
    width: f32,
    host: &mut HostState,
    devices: &AudioDevices,
    instrument_waits: bool,
    list_height: f32,
) {
    let applying = host.audio.applying;
    let pending = host.audio_pending() || instrument_waits;
    let desktop: &mut DesktopSettings = &mut host.desktop;
    let restart = &mut host.restart_audio;
    let frame = egui::Frame::group(ui.style());
    let content_width = (width - frame.total_margin().sum().x).max(0.0);
    ui.set_width(width);
    frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(content_width);
            ui.set_max_width(content_width);
            ui.horizontal(|ui| {
                ui.strong("Audio");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reconnect_enabled = !applying;
                    if ui
                        .add_enabled(reconnect_enabled, egui::Button::new("Reconnect"))
                        .clicked()
                    {
                        *restart = true;
                    }

                    *restart |= apply_button(ui, pending, applying);
                });
            });
            ui.separator();

            let spacing = ui.spacing().item_spacing.x;
            let (device_width, rate_width) = audio_column_widths(content_width, spacing);

            ui.horizontal_top(|ui| {
                ui.set_height(COLUMN_HEADER_HEIGHT + list_height);
                ui.set_max_width(content_width);
                device_column(
                    ui,
                    device_width,
                    "Output Device",
                    ["audio_list_scroll", "audio_output_pair_list_scroll"],
                    desktop,
                    list_height,
                    |ui, desktop| output_device_list(ui, desktop, &devices.outputs),
                    |ui, desktop| {
                        if desktop.audio_device.is_some()
                            && let Some(pair) =
                                pair_list(ui, devices.output_channels, desktop.output_pair())
                        {
                            desktop.set_output_pair(pair);
                        }
                    },
                );
                ui.separator();
                device_column(
                    ui,
                    device_width,
                    "Input Device",
                    ["audio_input_list_scroll", "audio_input_pair_list_scroll"],
                    desktop,
                    list_height,
                    |ui, desktop| input_device_list(ui, desktop, &devices.inputs),
                    |ui, desktop| {
                        if desktop.audio_input.is_some()
                            && let Some(pair) =
                                pair_list(ui, devices.input_channels, desktop.input_pair())
                        {
                            desktop.set_input_pair(pair);
                        }
                    },
                );
                ui.separator();
                column(
                    ui,
                    rate_width,
                    "Sample Rate",
                    "sample_rate_list_scroll",
                    list_height,
                    |ui| {
                        let default_selected = desktop.sample_rate.is_none();
                        if ui
                            .selectable_label(default_selected, "Device default")
                            .clicked()
                            && !default_selected
                        {
                            desktop.sample_rate = None;
                        }
                        for rate in SAMPLE_RATE_OPTIONS {
                            let selected = desktop.sample_rate == Some(rate);
                            if ui
                                .selectable_label(selected, format!("{rate} Hz"))
                                .clicked()
                                && !selected
                            {
                                desktop.sample_rate = Some(rate);
                            }
                        }
                    },
                );
            });
        });
    });
}

/// Starts the audio again with what was chosen. Returns whether it was clicked.
pub fn apply_button(ui: &mut egui::Ui, pending: bool, applying: bool) -> bool {
    let enabled = pending && !applying;
    let label = if applying {
        "Applying..."
    } else {
        "Apply changes"
    };
    let mut button = egui::Button::new(label);
    if enabled {
        button = button.fill(theme::apply(ui.visuals()));
    }
    ui.add_enabled(enabled, button).clicked()
}

/// Widths of each device column (output and input) and of the sample rate column.
fn audio_column_widths(content_width: f32, spacing: f32) -> (f32, f32) {
    let gaps = spacing * 4.0;
    let usable = (content_width - gaps - 2.0 * SEPARATOR_WIDTH).max(0.0);
    if usable <= 0.0 {
        return (0.0, 0.0);
    }
    let rate = (usable * 0.2).clamp(80.0, SAMPLE_RATE_COLUMN_WIDTH);
    let device = ((usable - rate) / 2.0).max(0.0);
    (device, rate)
}

/// Width the channel list and its separator take inside a device column.
fn nested_channels_width(spacing: f32) -> f32 {
    CHANNELS_LIST_WIDTH + SEPARATOR_WIDTH + 2.0 * spacing
}

/// A device list, with the selected device's channel pairs listed beside it.
#[allow(clippy::too_many_arguments)]
fn device_column(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    [device_list_id, pair_list_id]: [&str; 2],
    desktop: &mut DesktopSettings,
    list_height: f32,
    add_devices: impl FnOnce(&mut egui::Ui, &mut DesktopSettings),
    add_pairs: impl FnOnce(&mut egui::Ui, &mut DesktopSettings),
) {
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.set_max_width(width);
        ui.strong(title);
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.set_height(list_height);
            let spacing = ui.spacing().item_spacing.x;
            let device_width = (width - nested_channels_width(spacing)).max(0.0);
            ui.vertical(|ui| {
                ui.set_width(device_width);
                list(ui, device_list_id, device_width, list_height, |ui| {
                    add_devices(ui, desktop)
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(CHANNELS_LIST_WIDTH);
                list(ui, pair_list_id, CHANNELS_LIST_WIDTH, list_height, |ui| {
                    add_pairs(ui, desktop)
                });
            });
        });
    });
}

fn output_device_list(ui: &mut egui::Ui, desktop: &mut DesktopSettings, output_devices: &[String]) {
    let configured_outputs = desktop.audio_device.iter().cloned().collect::<Vec<_>>();
    let merged_outputs = merged_port_list(output_devices, &configured_outputs);
    if merged_outputs.is_empty() {
        ui.label("No audio output devices detected.");
    }
    for device in &merged_outputs {
        let selected = desktop.audio_device.as_deref() == Some(device.as_str());
        let unavailable = selected && !output_devices.iter().any(|listed| listed == device);
        let label = if unavailable {
            egui::RichText::new(device).color(theme::unavailable(ui.visuals()))
        } else {
            egui::RichText::new(device)
        };
        if truncated_selectable(ui, selected, label).clicked() && !selected {
            desktop.audio_device = Some(device.clone());
        }
    }
}

fn input_device_list(ui: &mut egui::Ui, desktop: &mut DesktopSettings, input_devices: &[String]) {
    let configured_inputs = desktop.audio_input.iter().cloned().collect::<Vec<_>>();
    let merged_inputs = merged_port_list(input_devices, &configured_inputs);
    if merged_inputs.is_empty() {
        ui.label("No audio input devices detected.");
    }
    for device in &merged_inputs {
        let selected = desktop.audio_input.as_deref() == Some(device.as_str());
        let unavailable = selected && !input_devices.iter().any(|listed| listed == device);
        let label = if unavailable {
            egui::RichText::new(device).color(theme::unavailable(ui.visuals()))
        } else {
            egui::RichText::new(device)
        };
        if truncated_selectable(ui, selected, label).clicked() && !selected {
            desktop.audio_input = Some(device.clone());
        }
    }
    let none_selected = desktop.audio_input.is_none();
    if truncated_selectable(ui, none_selected, "None (disabled)").clicked() && !none_selected {
        desktop.audio_input = None;
    }
}

/// Lists a device's channel pairs and returns the newly clicked one.
fn pair_list(ui: &mut egui::Ui, channels: Option<u16>, current: u16) -> Option<u16> {
    let channels = channels.unwrap_or(0);
    let pairs = audio::channel_pair_count(channels);
    let mut clicked = None;
    for pair in 0..pairs {
        let selected = pair == current;
        let label = audio::channel_pair_label(pair, channels);
        if truncated_selectable(ui, selected, label).clicked() && !selected {
            clicked = Some(pair);
        }
    }
    // The saved pair stays listed when the device is unplugged or offers fewer channels.
    if current >= pairs {
        let label = egui::RichText::new(audio::channel_pair_label(current, channels))
            .color(theme::unavailable(ui.visuals()));
        truncated_selectable(ui, true, label);
    }
    clicked
}

fn truncated_selectable(
    ui: &mut egui::Ui,
    selected: bool,
    label: impl Into<egui::WidgetText>,
) -> egui::Response {
    ui.add(
        egui::Button::selectable(selected, label)
            .frame_when_inactive(true)
            .truncate(),
    )
}
