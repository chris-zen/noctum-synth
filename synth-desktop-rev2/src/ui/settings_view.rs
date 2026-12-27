//! The Rev2's part of the Settings page.

use eframe::egui;
use serde::{Deserialize, Serialize};

use synth_core::{
    MeasuredBankId,
    dsp::{FilterOversampling, FilterType},
    midi::MidiChannel,
};
use synth_desktop_core::settings::{list, panel};
use synth_prophet::rev2::{LayerId, MultiMode, ReverbAlgorithm, SourceEngineKind};

use crate::{
    audio_render::EngineOptions, engine::SynthEngineControl, render_threads::RenderThreads,
};

/// Number of MIDI channels.
const MIDI_CHANNELS: u8 = 16;

/// The choices on the Settings tab that are the Rev2's, in
/// `prophet-rev2/config.json`. The others are the app's (see
/// [`synth_desktop_core::config::DesktopSettings`]).
#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    /// The MIDI channel of layer A in Multi Mode, from 0, with layer B on the
    /// next; `None` is off.
    #[serde(default)]
    pub multi_mode_channel: Option<u8>,
    #[serde(default)]
    pub filter_oversampling: FilterOversampling,
    /// Threads that render the synth, applied when the audio restarts.
    #[serde(default)]
    pub render_threads: RenderThreads,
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
}

impl Settings {
    pub fn multi_mode(&self) -> Option<MultiMode> {
        self.multi_mode_channel
            .map(|channel| MultiMode::new(MidiChannel::from_index(channel)))
    }

    /// What the render closure is built from, next to the device settings.
    pub fn engine_options(&self, filter_type: FilterType) -> EngineOptions {
        EngineOptions {
            filter_oversampling: self.filter_oversampling,
            filter_type,
            render_threads: self.render_threads,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            multi_mode_channel: None,
            filter_oversampling: FilterOversampling::Auto,
            render_threads: RenderThreads::AUTO,
            two_pole_self_oscillation: false,
            filter_output_saturation: false,
            control_divisor: default_control_divisor(),
            reverb_algorithm: ReverbAlgorithm::default(),
            source_engine_id: default_source_engine_id(),
            measured_bank_id: default_measured_bank_id(),
            blep_method_id: None,
        }
    }
}

const CONTROL_DIVISOR_OPTIONS: [u32; 8] = [1, 2, 4, 8, 16, 32, 64, 128];
const PANEL_SPACING: f32 = 12.0;

/// Draws the panels, and sends what changed to the engine; the number of render
/// threads waits for a new audio session. The lists are `list_height` high, and
/// `render_threads` is what there is to choose.
pub fn show(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    filter_type: FilterType,
    control: &SynthEngineControl,
    render_threads: &[RenderThreads],
    list_height: f32,
) {
    let full_width = ui.available_width();
    panel(ui, full_width, "Multi Mode", |ui, _| {
        let previous = settings.multi_mode();
        multi_mode_picker(ui, &mut settings.multi_mode_channel);
        if settings.multi_mode() != previous {
            control.set_multi_mode(settings.multi_mode());
        }
    });
    ui.add_space(PANEL_SPACING);

    // Subtracting the gaps the row adds keeps its right edge on the other panels'.
    let gap = ui.spacing().item_spacing.x;
    let width = ((full_width - 4.0 * gap) / 5.0).max(0.0);
    ui.horizontal_top(|ui| {
        oversampling_panel(ui, width, settings, control, list_height);
        filter_voicing_panel(ui, width, settings, filter_type, control, list_height);
        reverb_panel(ui, width, settings, control, list_height);
        control_rate_panel(ui, width, settings, control, list_height);
        render_threads_panel(ui, width, settings, render_threads, list_height);
    });
}

/// Picker for Multi Mode by the MIDI channel of layer A, from 0.
fn multi_mode_picker(ui: &mut egui::Ui, channel: &mut Option<u8>) {
    let label = |channel: Option<u8>| match channel {
        Some(channel) => {
            let multi_mode = MultiMode::new(MidiChannel::from_index(channel));
            let [a, b] = [LayerId::A, LayerId::B].map(|layer| multi_mode.channel(layer).number());
            format!("A on {a}, B on {b}")
        }
        None => "Off".to_owned(),
    };
    egui::ComboBox::from_id_salt("multi_mode")
        .selected_text(label(*channel))
        .show_ui(ui, |ui| {
            for choice in std::iter::once(None).chain((0..MIDI_CHANNELS).map(Some)) {
                ui.selectable_value(channel, choice, label(choice));
            }
        })
        .response
        .on_hover_text(
            "Plays each layer from its own MIDI channel with half the voices, \
             in place of Normal, Stack and Split",
        );
}

fn oversampling_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    control: &SynthEngineControl,
    list_height: f32,
) {
    panel(ui, width, "Filter Oversampling", |ui, width| {
        list(ui, "filter_oversampling_scroll", width, list_height, |ui| {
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
    list_height: f32,
) {
    panel(ui, width, "Reverb Algorithm", |ui, width| {
        list(ui, "reverb_algorithm_scroll", width, list_height, |ui| {
            for algorithm in ReverbAlgorithm::ALL {
                if ui
                    .selectable_value(&mut settings.reverb_algorithm, algorithm, algorithm.name())
                    .changed()
                {
                    control.set_reverb_algorithm(settings.reverb_algorithm);
                }
            }
        });
    });
}

fn control_rate_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    control: &SynthEngineControl,
    list_height: f32,
) {
    panel(ui, width, "Modulation Rate", |ui, width| {
        list(ui, "control_divisor_scroll", width, list_height, |ui| {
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
    list_height: f32,
) {
    panel(ui, width, "Filter Voicing", |ui, width| {
        // Only the OTA models have these; the other models ignore them.
        let applies = matches!(filter_type, FilterType::OtaCascade | FilterType::OtaLite);
        let unavailable = format!(
            "No effect with the {} filter model: select {}.",
            filter_type.name(),
            FilterType::OtaCascade.name(),
        );
        list(ui, "filter_voicing_scroll", width, list_height, |ui| {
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
    });
}

fn render_threads_panel(
    ui: &mut egui::Ui,
    width: f32,
    settings: &mut Settings,
    choices: &[RenderThreads],
    list_height: f32,
) {
    panel(ui, width, "Render Threads", |ui, width| {
        list(ui, "render_threads_list_scroll", width, list_height, |ui| {
            for &threads in choices {
                ui.selectable_value(&mut settings.render_threads, threads, threads.label())
                    .on_hover_text(
                        "The sound is the same with any number. Auto uses more \
                             than one where the system runs them with the audio \
                             callback (macOS). A change waits for Apply changes, as it \
                             restarts the audio.",
                    );
            }
        });
    });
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
}
