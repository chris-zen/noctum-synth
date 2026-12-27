//! What the desktop app and an instrument in it tell each other.
//!
//! The app owns the window, its tabs and bars, the audio session and what is one
//! for all instruments. It calls the instrument on the UI thread and passes it a
//! [`HostState`], in which the instrument reads how the app stands and changes
//! what is the app's: the master volume when its hardware sends one, or the
//! audio settings. No instrument sees the app itself.

use serde::{Deserialize, Serialize};

use crate::{
    analysis::real_time::RealTimeViewConfig,
    audio::{AppliedAudioConfig, AudioConfig},
    config::{DesktopSettings, SettingsFile},
    render::Monitor,
    viewport::WindowGeometry,
};

/// The app starts loud: the volume is not saved.
const INITIAL_MASTER_VOLUME: f32 = 1.0;

/// What the app shows of an instrument before asking it anything.
pub struct InstrumentInfo {
    pub name: &'static str,
    /// Whether it has something to show on [`Tab::Sequencer`]. The tab is left
    /// out if not.
    pub sequencer: bool,
    /// Its own views in the analysis window, after the shared one.
    pub analysis_tabs: &'static [&'static str],
}

/// What the instrument's engine is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EngineStatus {
    pub active_voices: usize,
    pub total_voices: usize,
    /// A sequence plays or records, so the window follows it at full rate.
    pub sequencing: bool,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Default, Serialize, Deserialize)]
pub enum Tab {
    /// Saved under its first name, which older builds know.
    #[default]
    #[serde(rename = "Parameters", alias = "Sound")]
    Sound,
    Sequencer,
    Settings,
}

/// The state of the app, as an instrument sees it.
pub struct HostState {
    /// Settings that every instrument shares, saved in `desktop.json`.
    pub desktop: SettingsFile<DesktopSettings>,
    /// The audio session: its sample rate, whether a new one is being started,
    /// and why the last one did not start.
    pub audio: AppliedAudioConfig,
    /// What [`Self::desktop`] asked for when the session was started. Where the
    /// two differ, a change waits for Apply.
    pub audio_in_use: AudioConfig<()>,
    /// Set it to start the audio again with the present settings. The app does
    /// so when the page is drawn.
    pub restart_audio: bool,
    pub tab: Tab,
    /// What the speakers play. An instrument asks [`Self::synth_muted`].
    pub monitor: Monitor,
    /// From 0 to 1, one for all instruments. An instrument sets it when it
    /// arrives by MIDI or an MCP tool.
    pub master_volume: f32,
}

impl HostState {
    /// Knows of no audio session yet, so [`Self::follow_audio`] reports also one
    /// that plays already.
    pub fn new(desktop: SettingsFile<DesktopSettings>) -> Self {
        Self {
            audio_in_use: desktop.audio_config(()),
            desktop,
            audio: AppliedAudioConfig::default(),
            restart_audio: false,
            tab: Tab::default(),
            monitor: Monitor::default(),
            master_volume: INITIAL_MASTER_VOLUME,
        }
    }

    /// Takes over what the audio manager reports. Returns whether a new session
    /// started since the last report, also one with the settings from before,
    /// because the new ones failed. Its engine is new in any case.
    pub fn follow_audio(&mut self, applied: AppliedAudioConfig) -> bool {
        let started = applied.generation != self.audio.generation;
        self.audio = applied;
        if started && self.audio.error.is_none() {
            self.desktop.sample_rate = self.audio.sample_rate_setting;
            self.audio_in_use = self.desktop.audio_config(());
        }
        started
    }

    /// Whether the instrument must be silent. The master volume is kept
    /// meanwhile, and is not sent to its hardware.
    pub fn synth_muted(&self) -> bool {
        self.monitor.synth_muted()
    }

    /// Whether the audio devices or the rate chosen are not those in use.
    pub fn audio_pending(&self) -> bool {
        self.desktop.audio_config(()) != self.audio_in_use
    }
}

/// How the app was left: its windows, its tab and what plays.
#[derive(Default)]
pub struct WindowSettings {
    pub tab: Tab,
    pub main_viewport: Option<WindowGeometry>,
    pub analysis_open: bool,
    pub analysis_viewport: Option<WindowGeometry>,
    /// 0 is the shared view, 1 the first of [`InstrumentInfo::analysis_tabs`].
    pub analysis_tab: usize,
    pub real_time: RealTimeViewConfig,
    pub monitor: Monitor,
    /// Whether the computer keyboard plays notes.
    pub computer_keyboard: bool,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::{
        audio::AppliedAudioConfig,
        config::{DesktopSettings, SettingsFile},
        host::{HostState, Tab},
    };

    #[test]
    fn a_tab_loads_by_its_old_and_its_new_name_and_is_saved_by_the_old() {
        for name in ["\"Parameters\"", "\"Sound\""] {
            assert_eq!(serde_json::from_str::<Tab>(name).unwrap(), Tab::Sound);
        }
        assert_eq!(
            serde_json::to_string(&Tab::Sound).unwrap(),
            "\"Parameters\""
        );
        for tab in [Tab::Sound, Tab::Sequencer, Tab::Settings] {
            let saved = serde_json::to_string(&tab).unwrap();
            assert_eq!(serde_json::from_str::<Tab>(&saved).unwrap(), tab);
        }
    }

    #[test]
    fn a_change_of_the_audio_waits_until_a_session_starts_with_it() {
        let mut host = host();
        assert!(!host.audio_pending());
        host.desktop.sample_rate = Some(96_000);
        assert!(host.audio_pending());

        // Nothing new while the old session plays.
        assert!(!host.follow_audio(AppliedAudioConfig::default()));
        assert!(host.audio_pending());

        assert!(host.follow_audio(applied(1, Some(96_000), None)));
        assert!(!host.audio_pending());
        assert_eq!(host.audio.generation, 1);
        assert!(!host.follow_audio(applied(1, Some(96_000), None)));
    }

    #[test]
    fn a_recovered_session_leaves_the_failed_choice_waiting() {
        let mut host = host();
        host.desktop.audio_device = Some("Unplugged".into());
        assert!(host.follow_audio(applied(1, None, Some("no such device"))));
        assert_eq!(host.desktop.audio_device.as_deref(), Some("Unplugged"));
        assert!(host.audio_pending());
    }

    fn applied(generation: u64, rate: Option<u32>, error: Option<&str>) -> AppliedAudioConfig {
        AppliedAudioConfig {
            sample_rate: rate.unwrap_or(48_000),
            sample_rate_setting: rate,
            applying: false,
            error: error.map(str::to_owned),
            generation,
        }
    }

    fn host() -> HostState {
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        HostState::new(desktop)
    }
}
