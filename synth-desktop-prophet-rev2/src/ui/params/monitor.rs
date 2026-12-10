use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::{engine::SynthEngineControl, ui::widgets::framed_selectable};

pub(crate) const SEGMENT_GAP: f32 = 1.0;

/// What the speakers play: the synth, the audio input, both or neither.
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Monitor {
    Off,
    #[default]
    Synth,
    External,
    Both,
}

impl Monitor {
    const ALL: [Self; 4] = [Self::Off, Self::Synth, Self::External, Self::Both];

    pub fn synth_muted(self) -> bool {
        matches!(self, Self::Off | Self::External)
    }

    pub fn input_enabled(self) -> bool {
        matches!(self, Self::External | Self::Both)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Synth => "Synth",
            Self::External => "Ext",
            Self::Both => "Both",
        }
    }

    fn hover_text(self) -> &'static str {
        match self {
            Self::Off => "Play nothing",
            Self::Synth => "Play the synth only",
            Self::External => "Play the audio input only (choose the input device in Settings)",
            Self::Both => {
                "Play the synth and the audio input (choose the input device in Settings)"
            }
        }
    }
}

/// Segmented control that picks the [`Monitor`] and applies it to the engine.
pub(crate) fn monitor_selector(
    ui: &mut egui::Ui,
    engine: &SynthEngineControl,
    monitor: &mut Monitor,
    master_volume: f32,
) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = SEGMENT_GAP;
        for choice in Monitor::ALL {
            if framed_selectable(ui, *monitor == choice, choice.label())
                .on_hover_text(choice.hover_text())
                .clicked()
            {
                *monitor = choice;
                apply(engine, choice, master_volume);
            }
        }
    });
}

fn apply(engine: &SynthEngineControl, monitor: Monitor, master_volume: f32) {
    engine.set_input_enabled(monitor.input_enabled());
    if monitor.synth_muted() {
        engine.mute_all_layers();
    } else {
        engine.set_output_muted(false);
        engine.set_master_volume_audio_only(master_volume);
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::params::monitor::Monitor;

    #[test]
    fn each_choice_selects_its_sources() {
        for (monitor, synth_muted, input_enabled) in [
            (Monitor::Off, true, false),
            (Monitor::Synth, false, false),
            (Monitor::External, true, true),
            (Monitor::Both, false, true),
        ] {
            assert_eq!(monitor.synth_muted(), synth_muted, "{monitor:?}");
            assert_eq!(monitor.input_enabled(), input_enabled, "{monitor:?}");
        }
    }
}
