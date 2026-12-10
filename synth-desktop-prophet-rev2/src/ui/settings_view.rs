use eframe::egui;
use serde::{Deserialize, Serialize};

use synth_core::{
    MeasuredBankId,
    dsp::{FilterOversampling, FilterType},
    midi::clock::{MidiClockMode, MidiTransportState},
};
use synth_prophet::rev2::{ReverbAlgorithm, SourceEngineKind};

use synth_desktop_core::{
    audio::{self, AppliedAudioConfig},
    config::{DesktopSettings, MidiSettings},
    mcp::{MAX_RENDER_SECONDS_LIMIT, MIN_PORT, McpSettings, McpStatus, generate_token},
    midi::{
        MidiInputEntry, PortConnectionState, list_input_ports, list_output_ports, merged_port_list,
    },
};

use crate::{
    audio_render::{AudioManager, EngineOptions},
    engine::SynthEngineControl,
    mcp::McpServerManager,
    midi,
};

/// Number of MIDI channels.
const MIDI_CHANNELS: u8 = 16;

fn midi_channel_label(channel: Option<u8>) -> String {
    match channel {
        Some(channel) => (channel + 1).to_string(),
        None => "All".to_owned(),
    }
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

/// Choices of the Rev2 app, kept in `prophet-rev2/config.json`. The audio
/// device and theme are shared by every instrument and live in `desktop.json`
/// (see [`synth_desktop_core::config::DesktopSettings`]).
#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub midi: MidiSettings,
    #[serde(default)]
    pub filter_oversampling: FilterOversampling,
    /// Lets the 2-pole filter self-oscillate, as the Peak's does.
    #[serde(default)]
    pub two_pole_self_oscillation: bool,
    /// Adds the saturation that follows the Peak's filter.
    #[serde(default)]
    pub filter_output_saturation: bool,
    #[serde(default = "default_control_divisor")]
    pub control_divisor: u32,
    /// Which reverb the Reverb effect runs.
    #[serde(default)]
    pub reverb_algorithm: ReverbAlgorithm,
    #[serde(default = "default_source_engine_id")]
    pub source_engine_id: String,
    #[serde(default = "default_measured_bank_id")]
    pub measured_bank_id: String,
    #[serde(default)]
    pub blep_method_id: Option<String>,
    #[serde(default)]
    pub mcp: McpSettings,
}

impl Settings {
    /// What the render closure is built from, next to the device settings.
    pub fn engine_options(&self, filter_type: FilterType) -> EngineOptions {
        EngineOptions {
            filter_oversampling: self.filter_oversampling,
            filter_type,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            midi: MidiSettings::default(),
            filter_oversampling: FilterOversampling::Auto,
            two_pole_self_oscillation: false,
            filter_output_saturation: false,
            control_divisor: default_control_divisor(),
            reverb_algorithm: ReverbAlgorithm::default(),
            source_engine_id: default_source_engine_id(),
            measured_bank_id: default_measured_bank_id(),
            blep_method_id: None,
            mcp: McpSettings::default(),
        }
    }
}

const SAMPLE_RATE_OPTIONS: [u32; 5] = [44_100, 48_000, 88_200, 96_000, 192_000];
const CONTROL_DIVISOR_OPTIONS: [u32; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

/// Height of a column's title and separator, above its list.
const COLUMN_HEADER_HEIGHT: f32 = 27.0;
/// Page height outside the lists, used until the first frame has been measured.
const ESTIMATED_PAGE_OVERHEAD: f32 = 420.0;
/// The lists stop shrinking here, and the page scrolls instead.
const MIN_LIST_HEIGHT: f32 = 64.0;
const PANEL_SPACING: f32 = 12.0;
const SAMPLE_RATE_COLUMN_WIDTH: f32 = 160.0;
const CHANNELS_LIST_WIDTH: f32 = 60.0;
const SEPARATOR_WIDTH: f32 = 8.0;
const APPLY_BUTTON_FILL: egui::Color32 = egui::Color32::from_rgb(40, 100, 180);
const UNAVAILABLE_PORT_COLOR: egui::Color32 = egui::Color32::from_rgb(220, 80, 80);
const MCP_RUNNING_COLOR: egui::Color32 = egui::Color32::from_rgb(80, 180, 100);

/// Snapshot of the audio settings currently in use by the live audio session.
#[derive(Clone)]
pub struct AudioBaseline {
    pub audio_device: Option<String>,
    pub output_pair: u16,
    pub audio_input: Option<String>,
    pub input_pair: u16,
    pub sample_rate: Option<u32>,
}

impl AudioBaseline {
    pub fn from_settings(settings: &DesktopSettings) -> Self {
        Self {
            audio_device: settings.audio_device.clone(),
            output_pair: settings.output_pair(),
            audio_input: settings.audio_input.clone(),
            input_pair: settings.input_pair(),
            sample_rate: settings.sample_rate,
        }
    }
}

/// Draws the Settings tab. Returns true when settings changed in a way that
/// should be saved right away (the MCP server was applied).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    desktop: &mut DesktopSettings,
    baseline: &AudioBaseline,
    applied: &AppliedAudioConfig,
    audio_manager: &AudioManager,
    filter_type: FilterType,
    control: &crate::engine::SynthEngineControl,
    midi_inputs: &mut midi::MidiInputManager,
    mcp: &mut McpServerManager,
) -> bool {
    let mut save_now = false;
    let previous_clock_mode = settings.midi.clock_mode;
    let previous_clock_source = settings.midi.clock_source.clone();
    let previous_output_clock_mode = settings.midi.output_clock_mode;
    let midi_input_ports = list_input_ports();
    let midi_output_ports = list_output_ports();
    midi_inputs.refresh_available_ports();
    control.midi_output().refresh_available_ports();
    let audio_devices = audio::list_output_devices();
    let audio_inputs = audio::list_input_devices();
    let output_channels = desktop
        .audio_device
        .as_deref()
        .and_then(audio::output_channel_count);
    let input_channels = desktop
        .audio_input
        .as_deref()
        .and_then(audio::input_channel_count);

    let output_pending = desktop.audio_device != baseline.audio_device
        || desktop.output_pair() != baseline.output_pair;
    let input_pending =
        desktop.audio_input != baseline.audio_input || desktop.input_pair() != baseline.input_pair;
    let rate_pending = desktop.sample_rate != baseline.sample_rate;
    let audio_pending = output_pending || input_pending || rate_pending;

    let overhead_id = egui::Id::new("settings_page_overhead");
    let measured_overhead = ui.data(|data| data.get_temp::<f32>(overhead_id));
    let list_heights = ListHeights::new(ui, measured_overhead);

    let scroll = egui::ScrollArea::vertical()
        .id_salt("settings_scroll")
        .show(ui, |ui| {
            let full_width = ui.available_width();

            midi_settings_panel(
                ui,
                full_width,
                &mut settings.midi,
                midi_inputs,
                control,
                &midi_input_ports,
                &midi_output_ports,
                list_heights.midi,
            );
            ui.add_space(PANEL_SPACING);

            audio_settings_panel(
                ui,
                full_width,
                audio_pending,
                applied,
                desktop,
                settings.engine_options(filter_type),
                audio_manager,
                &audio_devices,
                &audio_inputs,
                output_channels,
                input_channels,
                list_heights.audio,
            );
            ui.add_space(PANEL_SPACING);

            let half_width = ((full_width - PANEL_SPACING) / 2.0).max(0.0);
            ui.horizontal_top(|ui| {
                oversampling_panel(ui, half_width, settings, control, list_heights.rates);
                control_rate_panel(ui, half_width, settings, control, list_heights.rates);
            });
            ui.add_space(PANEL_SPACING);

            ui.horizontal_top(|ui| {
                filter_voicing_panel(ui, half_width, settings, filter_type, control);
                general_panel(ui, half_width, desktop);
            });
            ui.add_space(PANEL_SPACING);

            reverb_panel(ui, full_width, settings, control);
            ui.add_space(PANEL_SPACING);

            mcp_panel(ui, full_width, &mut settings.mcp, mcp, &mut save_now);
        });

    // Everything on the page except the lists, as laid out this frame. The next
    // frame sizes the lists to what is left of the window.
    let overhead = scroll.content_size.y - list_heights.total();
    if measured_overhead.is_none_or(|previous| (previous - overhead).abs() > 0.5) {
        ui.data_mut(|data| data.insert_temp(overhead_id, overhead));
        ui.ctx().request_repaint();
    }

    midi_inputs.sync(
        &settings.midi.inputs,
        settings.midi.clock_source.as_deref(),
        settings.midi.clock_mode,
    );
    if settings.midi.clock_mode != previous_clock_mode {
        control.set_midi_clock_mode(settings.midi.clock_mode);
    } else if settings.midi.clock_source != previous_clock_source
        && settings.midi.clock_mode.receives_clock()
    {
        control.set_midi_clock_mode(MidiClockMode::Off);
        control.set_midi_clock_mode(settings.midi.clock_mode);
    }
    if settings.midi.output_clock_mode != previous_output_clock_mode {
        control.set_midi_output_clock_mode(settings.midi.output_clock_mode);
    }
    save_now
}

#[allow(clippy::too_many_arguments)]
fn midi_settings_panel(
    ui: &mut egui::Ui,
    width: f32,
    midi: &mut MidiSettings,
    midi_inputs: &mut midi::MidiInputManager,
    control: &SynthEngineControl,
    midi_input_ports: &[String],
    midi_output_ports: &[String],
    list_height: f32,
) {
    let frame = egui::Frame::group(ui.style());
    let content_width = (width - frame.total_margin().sum().x).max(0.0);
    ui.set_width(width);
    frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(content_width);
            ui.set_max_width(content_width);
            ui.strong("MIDI");
            ui.separator();

            let (input_width, output_width) =
                midi_column_widths(content_width, ui.spacing().item_spacing.x);

            ui.horizontal_top(|ui| {
                ui.set_height(COLUMN_HEADER_HEIGHT + list_height);
                let configured_inputs: Vec<String> =
                    midi.inputs.iter().map(|entry| entry.port.clone()).collect();
                let merged_inputs = merged_port_list(midi_input_ports, &configured_inputs);

                settings_column(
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
                                && midi_inputs.connection_state(port)
                                    != PortConnectionState::Connected;
                            let mut clock_change = None;

                            ui.horizontal(|ui| {
                                let label = if unavailable {
                                    egui::RichText::new(port).color(UNAVAILABLE_PORT_COLOR)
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
                                        midi.inputs.push(MidiInputEntry::new(port.clone()));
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
                                                ui.toggle_value(&mut entry.forward, "Forward");
                                                ui.toggle_value(&mut entry.patches, "Patches");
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
                                                midi_channel_picker(ui, port, &mut entry.channel);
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

                ui.separator();

                let configured_outputs = midi.output_port.iter().cloned().collect::<Vec<_>>();
                let merged_outputs = merged_port_list(midi_output_ports, &configured_outputs);

                settings_column(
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
                            let selected = midi.output_port.as_deref() == Some(port.as_str());
                            let unavailable = selected
                                && control.midi_output().connection_state()
                                    != PortConnectionState::Connected;

                            let label = if unavailable {
                                egui::RichText::new(port).color(UNAVAILABLE_PORT_COLOR)
                            } else {
                                egui::RichText::new(port)
                            };
                            if ui.selectable_label(selected, label).clicked()
                                && (!selected || !control.midi_output_connected())
                            {
                                midi.output_port = Some(port.clone());
                                control.set_midi_output_port(Some(port));
                            }
                        }
                        let none_selected = midi.output_port.is_none();
                        if ui
                            .selectable_label(none_selected, "None (disconnect)")
                            .clicked()
                            && !none_selected
                        {
                            midi.output_port = None;
                            control.set_midi_output_port(None);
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
                        } else if let Some(status) = control.clock_status_for_ui() {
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

                    ui.strong("MIDI Output Clock");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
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
                                    midi.output_clock_mode == mode,
                                    mode.name(),
                                ));
                                if response.clicked() {
                                    midi.output_clock_mode = mode;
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
                });
        });
    });
}

/// List heights that make the panels fill the window.
struct ListHeights {
    midi: f32,
    audio: f32,
    rates: f32,
}

impl ListHeights {
    /// The audio panel lists the most devices, so it takes the largest share.
    const AUDIO_WEIGHT: f32 = 2.0;
    const WEIGHT_SUM: f32 = Self::AUDIO_WEIGHT + 2.0;

    /// `overhead` is the page height outside the lists measured on the previous
    /// frame; the first frame estimates it.
    fn new(ui: &egui::Ui, overhead: Option<f32>) -> Self {
        let overhead = overhead.unwrap_or(ESTIMATED_PAGE_OVERHEAD);
        Self::split(ui.available_height() - overhead)
    }

    /// The height the lists take on the page; the two bottom lists sit side by side.
    fn total(&self) -> f32 {
        self.midi + self.audio + self.rates
    }

    /// Shares the height left for lists out between the panels.
    fn split(lists_height: f32) -> Self {
        let unit = lists_height.max(0.0).floor() / Self::WEIGHT_SUM;
        let list = |weight: f32| (unit * weight).max(MIN_LIST_HEIGHT);
        Self {
            midi: list(1.0),
            audio: list(Self::AUDIO_WEIGHT),
            rates: list(1.0),
        }
    }
}

/// Renders a fixed-height settings group whose frame fits within `width`. The
/// content width (already accounting for the frame margins) is passed to
/// `add_contents` so inner widgets never overflow the right edge.
fn settings_panel(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) {
    let frame = egui::Frame::group(ui.style());
    let content_width = (width - frame.total_margin().sum().x).max(0.0);
    frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(content_width);
            ui.strong(title);
            ui.separator();
            add_contents(ui, content_width);
        });
    });
}

/// Scrolling list area used by the selectable-option panels.
fn settings_list(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    max_height: f32,
    add_items: impl FnOnce(&mut egui::Ui),
) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .min_scrolled_height(max_height)
        .max_height(max_height)
        .auto_shrink([true, false])
        .show(ui, |ui| {
            ui.set_width(width);
            add_items(ui);
        });
}

fn settings_column(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    list_id: &str,
    list_height: f32,
    add_items: impl FnOnce(&mut egui::Ui),
) {
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.set_max_width(width);
        ui.strong(title);
        ui.separator();
        settings_list(ui, list_id, width, list_height, add_items);
    });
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

/// Widths of the MIDI input and output columns. Each input row carries a channel
/// picker and four toggles, so the input column takes the larger share.
fn midi_column_widths(content_width: f32, spacing: f32) -> (f32, f32) {
    const INPUT_SHARE: f32 = 0.62;
    let usable = (content_width - 2.0 * spacing - SEPARATOR_WIDTH).max(0.0);
    let input = usable * INPUT_SHARE;
    (input, usable - input)
}

/// Widths of each device column (output and input) and of the sample rate column.
fn audio_column_widths(content_width: f32, spacing: f32) -> (f32, f32) {
    let gaps = spacing * 4.0;
    let usable = (content_width - gaps - 2.0 * SEPARATOR_WIDTH).max(0.0);
    if usable <= 0.0 {
        return (0.0, 0.0);
    }
    let rate = (usable * 0.26).clamp(80.0, SAMPLE_RATE_COLUMN_WIDTH);
    let device = ((usable - rate) / 2.0).max(0.0);
    (device, rate)
}

/// Width the channel list and its separator take inside a device column.
fn nested_channels_width(spacing: f32) -> f32 {
    CHANNELS_LIST_WIDTH + SEPARATOR_WIDTH + 2.0 * spacing
}

#[allow(clippy::too_many_arguments)]
fn audio_settings_panel(
    ui: &mut egui::Ui,
    width: f32,
    pending: bool,
    applied: &AppliedAudioConfig,
    desktop: &mut DesktopSettings,
    options: EngineOptions,
    audio_manager: &AudioManager,
    output_devices: &[String],
    input_devices: &[String],
    output_channels: Option<u16>,
    input_channels: Option<u16>,
    list_height: f32,
) {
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
                    let reconnect_enabled = !applied.applying;
                    if ui
                        .add_enabled(reconnect_enabled, egui::Button::new("Reconnect"))
                        .clicked()
                    {
                        audio_manager.apply(desktop.audio_config(options));
                    }

                    let enabled = pending && !applied.applying;
                    let label = if applied.applying {
                        "Applying..."
                    } else {
                        "Apply changes"
                    };
                    let mut button = egui::Button::new(label);
                    if enabled {
                        button = button.fill(APPLY_BUTTON_FILL);
                    }
                    if ui.add_enabled(enabled, button).clicked() {
                        audio_manager.apply(desktop.audio_config(options));
                    }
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
                    |ui, desktop| output_device_list(ui, desktop, output_devices),
                    |ui, desktop| {
                        if desktop.audio_device.is_some()
                            && let Some(pair) =
                                pair_list(ui, output_channels, desktop.output_pair())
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
                    |ui, desktop| input_device_list(ui, desktop, input_devices),
                    |ui, desktop| {
                        if desktop.audio_input.is_some()
                            && let Some(pair) = pair_list(ui, input_channels, desktop.input_pair())
                        {
                            desktop.set_input_pair(pair);
                        }
                    },
                );
                ui.separator();
                settings_column(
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
                settings_list(ui, device_list_id, device_width, list_height, |ui| {
                    add_devices(ui, desktop)
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(CHANNELS_LIST_WIDTH);
                settings_list(ui, pair_list_id, CHANNELS_LIST_WIDTH, list_height, |ui| {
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
            egui::RichText::new(device).color(UNAVAILABLE_PORT_COLOR)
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
            egui::RichText::new(device).color(UNAVAILABLE_PORT_COLOR)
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
            .color(UNAVAILABLE_PORT_COLOR);
        truncated_selectable(ui, true, label);
    }
    clicked
}

fn oversampling_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    control: &SynthEngineControl,
    list_height: f32,
) {
    settings_panel(ui, width, "Filter Oversampling", |ui, width| {
        settings_list(ui, "filter_oversampling_scroll", width, list_height, |ui| {
            for (mode, label) in [
                (FilterOversampling::Auto, "Auto"),
                (FilterOversampling::Off, "Off"),
                (FilterOversampling::X2, "2x"),
                (FilterOversampling::X4, "4x"),
            ] {
                if ui
                    .selectable_value(&mut settings.filter_oversampling, mode, label)
                    .changed()
                {
                    control.set_filter_oversampling(settings.filter_oversampling);
                }
            }
        });
    });
}

fn reverb_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    control: &SynthEngineControl,
) {
    settings_panel(ui, width, "Reverb Algorithm", |ui, _width| {
        ui.horizontal_wrapped(|ui| {
            for algorithm in ReverbAlgorithm::ALL {
                if ui
                    .selectable_value(&mut settings.reverb_algorithm, algorithm, algorithm.name())
                    .changed()
                {
                    control.set_reverb_algorithm(settings.reverb_algorithm);
                }
            }
        });
        ui.add_space(8.0);
    });
}

fn control_rate_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    control: &SynthEngineControl,
    list_height: f32,
) {
    settings_panel(ui, width, "Modulation Rate", |ui, width| {
        settings_list(ui, "control_divisor_scroll", width, list_height, |ui| {
            for divisor in CONTROL_DIVISOR_OPTIONS {
                let label = if divisor == 1 {
                    "Sample rate".to_owned()
                } else {
                    format!("Sample rate / {divisor}")
                };
                if ui
                    .selectable_value(&mut settings.control_divisor, divisor, label)
                    .changed()
                {
                    control.set_control_divisor(settings.control_divisor);
                }
            }
        });
    });
}

fn filter_voicing_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    filter_type: FilterType,
    control: &SynthEngineControl,
) {
    settings_panel(ui, width, "Filter Voicing", |ui, _width| {
        // Only the OTA models have these; the other models ignore them.
        let applies = matches!(filter_type, FilterType::OtaCascade | FilterType::OtaLite);
        let unavailable = format!(
            "No effect with the {} filter model: select {}.",
            filter_type.name(),
            FilterType::OtaCascade.name(),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let self_oscillation = ui
                .add_enabled(
                    applies,
                    egui::Checkbox::new(
                        &mut settings.two_pole_self_oscillation,
                        "2-pole self-oscillation",
                    ),
                )
                .on_hover_text("On, the 2-pole filter self-oscillates like the Peak's. Off, it rings without oscillating, like the Rev2's.")
                .on_disabled_hover_text(&unavailable);
            if self_oscillation.changed() {
                control.set_two_pole_self_oscillation(settings.two_pole_self_oscillation);
            }
            let saturation = ui
                .add_enabled(
                    applies,
                    egui::Checkbox::new(
                        &mut settings.filter_output_saturation,
                        "Output saturation",
                    ),
                )
                .on_hover_text("Adds the saturation that follows the Peak's filter: harmonics on self-oscillation, distortion on loud patches.")
                .on_disabled_hover_text(&unavailable);
            if saturation.changed() {
                control.set_filter_output_saturation(settings.filter_output_saturation);
            }
        });
        ui.add_space(8.0);
    });
}

fn general_panel(ui: &mut egui::Ui, width: f32, desktop: &mut DesktopSettings) {
    settings_panel(ui, width, "General", |ui, _width| {
        ui.checkbox(&mut desktop.dark_theme, "Dark theme");
        ui.add_space(8.0);
    });
}

/// Lets an AI client edit sounds through the embedded MCP server.
fn mcp_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut McpSettings,
    manager: &mut McpServerManager,
    save_now: &mut bool,
) {
    settings_panel(ui, width, "MCP server (AI sound design)", |ui, _| {
        let was_enabled = settings.enabled;
        ui.checkbox(&mut settings.enabled, "Enable MCP server")
            .on_hover_text("Lets an AI client such as Claude read and edit the live patch");
        if settings.enabled != was_enabled {
            manager.apply(settings, ui.ctx());
            *save_now = true;
        }
        ui.add_space(4.0);

        egui::Grid::new("mcp_settings_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Port");
                ui.add(egui::DragValue::new(&mut settings.port).range(MIN_PORT..=u16::MAX));
                ui.end_row();

                ui.label("Access token");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut settings.auth_token)
                            .hint_text("none (this computer only)")
                            .desired_width(280.0),
                    );
                    if ui.button("Generate").clicked() {
                        settings.auth_token = generate_token();
                    }
                    if !settings.auth_token.is_empty() && ui.button("Clear").clicked() {
                        settings.auth_token.clear();
                    }
                });
                ui.end_row();

                ui.label("Longest render");
                ui.add(
                    egui::DragValue::new(&mut settings.max_render_seconds)
                        .range(1..=MAX_RENDER_SECONDS_LIMIT)
                        .suffix(" s"),
                );
                ui.end_row();
            });
        ui.checkbox(
            &mut settings.allow_lan,
            "Allow other computers on the network",
        );
        if settings.allow_lan {
            ui.colored_label(
                UNAVAILABLE_PORT_COLOR,
                "Anyone on the network who has the token can change and save your patches.",
            );
        }
        ui.checkbox(
            &mut settings.allow_overwrite_patches,
            "Allow the AI to overwrite existing patches",
        )
        .on_hover_text("Off: the AI can only create new patches and update ones it created");

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            match manager.status() {
                McpStatus::Running(address) => {
                    ui.colored_label(MCP_RUNNING_COLOR, format!("Running on {address}"));
                }
                McpStatus::Stopped => {
                    ui.label("Stopped");
                }
                McpStatus::Error(error) => {
                    ui.colored_label(UNAVAILABLE_PORT_COLOR, format!("Error: {error}"));
                }
            }
            if settings.enabled && manager.is_pending(settings) {
                let button = egui::Button::new("Apply changes").fill(APPLY_BUTTON_FILL);
                if ui.add(button).clicked() {
                    manager.apply(settings, ui.ctx());
                    *save_now = true;
                }
            }
        });

        ui.add_space(4.0);
        let command = mcp_connect_command(settings);
        ui.horizontal(|ui| {
            ui.label("Connect Claude Code:");
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(command.clone());
            }
        });
        ui.add(egui::Label::new(egui::RichText::new(command).monospace()).wrap());
    });
}

/// `claude mcp add` command that connects Claude Code to this server.
fn mcp_connect_command(settings: &McpSettings) -> String {
    let mut command = format!(
        "claude mcp add --transport http noctum {}",
        settings.local_url()
    );
    let token = settings.auth_token.trim();
    if !token.is_empty() {
        command.push_str(&format!(" --header \"Authorization: Bearer {token}\""));
    }
    command
}

fn default_control_divisor() -> u32 {
    1
}

fn default_source_engine_id() -> String {
    SourceEngineKind::default_engine().id().to_owned()
}

fn default_measured_bank_id() -> String {
    MeasuredBankId::ALL[0].0.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_height_is_shared_by_the_lists() {
        let lists = ListHeights::split(400.0);
        assert_eq!(
            (lists.midi, lists.audio, lists.rates),
            (100.0, 200.0, 100.0)
        );

        let small = ListHeights::split(-30.0);
        assert_eq!(
            (small.midi, small.audio, small.rates),
            (MIN_LIST_HEIGHT, MIN_LIST_HEIGHT, MIN_LIST_HEIGHT)
        );
    }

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

    #[test]
    fn missing_oscillator_ids_use_the_defaults() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("source_engine_id");
        object.remove("measured_bank_id");
        object.remove("blep_method_id");

        let settings: Settings = serde_json::from_value(value).unwrap();

        assert_eq!(
            settings.source_engine_id,
            SourceEngineKind::default_engine().id()
        );
        assert_eq!(settings.measured_bank_id, MeasuredBankId::ALL[0].0);
        assert_eq!(settings.blep_method_id, None);
    }

    #[test]
    fn missing_mcp_settings_keep_the_server_off() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        value.as_object_mut().unwrap().remove("mcp");

        let settings: Settings = serde_json::from_value(value).unwrap();

        assert_eq!(settings.mcp, McpSettings::default());
        assert!(!settings.mcp.enabled);
    }

    #[test]
    fn connect_command_includes_the_token_when_set() {
        let mut settings = McpSettings::default();
        assert_eq!(
            mcp_connect_command(&settings),
            "claude mcp add --transport http noctum http://127.0.0.1:7411/mcp"
        );
        settings.auth_token = "abc".into();
        assert!(mcp_connect_command(&settings).ends_with("--header \"Authorization: Bearer abc\""));
    }
}
