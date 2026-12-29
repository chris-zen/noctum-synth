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

/// What the app shows of an instrument before asking it anything.
pub struct InstrumentInfo {
    pub name: &'static str,
    /// Its folder in the config root. The app's settings call it so too.
    pub folder: &'static str,
    /// Whether it has something to show on [`Tab::Sequencer`]. The tab is left
    /// out if not.
    pub sequencer: bool,
    /// How many pads the computer keyboard plays, instead of notes; see
    /// [`ComputerKeyboard::set_pads`](crate::computer_keyboard::ComputerKeyboard::set_pads).
    /// 0 for an instrument that plays notes.
    pub pads: usize,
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
    /// Older builds saved it under another name.
    #[default]
    #[serde(alias = "Parameters")]
    Sound,
    Sequencer,
    Settings,
}

/// A new audio session, whose engine knows nothing yet.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum NewSession {
    /// The first of this run.
    First,
    /// Asked for, or started because a device came back.
    Restarted,
    /// The one from before, started again because the new settings failed.
    Recovered,
}

/// The state of the app, as an instrument sees it.
pub struct HostState {
    /// The settings of the app, saved in `desktop.json`. Its
    /// [`DesktopSettings::window`] and volume are how the app was left, not how it
    /// is.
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
    /// The tab that is open, always one that the instrument has:
    /// [`Self::fit_tab`].
    pub tab: Tab,
    /// The tab that was asked for and that the instrument does not have.
    missing_tab: Option<Tab>,
    /// What the speakers play. An instrument asks [`Self::synth_muted`].
    pub monitor: Monitor,
    /// From 0 to 1, one for all instruments. An instrument sets it when it
    /// arrives by MIDI or an MCP tool.
    pub master_volume: f32,
}

impl HostState {
    /// The app as `desktop` says it was left. Knows of no audio session yet, so
    /// [`Self::follow_audio`] reports also one that plays already.
    pub fn new(desktop: SettingsFile<DesktopSettings>) -> Self {
        Self {
            audio_in_use: desktop.audio_config(()),
            tab: desktop.window.tab,
            missing_tab: None,
            monitor: desktop.window.monitor,
            master_volume: desktop.master_volume,
            desktop,
            audio: AppliedAudioConfig::default(),
            restart_audio: false,
        }
    }

    /// Opens [`Tab::Sound`] in place of a tab that the instrument does not have, and
    /// that tab again with an instrument that has it.
    pub fn fit_tab(&mut self, info: &InstrumentInfo) {
        if self.tab == Tab::Sequencer && !info.sequencer {
            self.missing_tab = Some(self.tab);
            self.tab = Tab::Sound;
        } else if info.sequencer && self.tab == Tab::Sound {
            self.tab = self.missing_tab.take().unwrap_or(Tab::Sound);
        } else if self.tab != Tab::Sound {
            self.missing_tab = None;
        }
    }

    /// The tab to open the next time. One that the instrument lacks stays saved
    /// until the user opens another.
    pub fn tab_to_save(&self) -> Tab {
        match self.tab {
            Tab::Sound => self.missing_tab.unwrap_or(Tab::Sound),
            tab => tab,
        }
    }

    /// Takes over what the audio manager reports. Returns the session that
    /// started since the last report, if one did.
    pub fn follow_audio(&mut self, applied: AppliedAudioConfig) -> Option<NewSession> {
        let first = self.audio.generation == 0;
        let started = applied.generation != self.audio.generation;
        self.audio = applied;
        if !started {
            return None;
        }
        if self.audio.error.is_some() {
            return Some(if first {
                NewSession::First
            } else {
                NewSession::Recovered
            });
        }
        // The first may play on another device than the saved one, which is not
        // there today. That must not replace the rate chosen for it.
        if !first {
            self.desktop.sample_rate = self.audio.sample_rate_setting;
        }
        self.audio_in_use = self.desktop.audio_config(());
        Some(if first {
            NewSession::First
        } else {
            NewSession::Restarted
        })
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
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    pub tab: Tab,
    pub main_viewport: Option<WindowGeometry>,
    pub analysis_open: bool,
    pub analysis_viewport: Option<WindowGeometry>,
    /// The open one of [`InstrumentInfo::analysis_tabs`]. `None`, or a name that
    /// the instrument does not have, is the shared view.
    pub analysis_view: Option<String>,
    #[serde(rename = "analysis_real_time")]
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
        host::{HostState, InstrumentInfo, NewSession, Tab},
    };

    #[test]
    fn a_tab_loads_by_its_old_and_its_new_name() {
        for name in ["\"Parameters\"", "\"Sound\""] {
            assert_eq!(serde_json::from_str::<Tab>(name).unwrap(), Tab::Sound);
        }
        for tab in [Tab::Sound, Tab::Sequencer, Tab::Settings] {
            let saved = serde_json::to_string(&tab).unwrap();
            assert_eq!(serde_json::from_str::<Tab>(&saved).unwrap(), tab);
        }
    }

    #[test]
    fn a_tab_that_is_not_there_opens_sound_and_stays_saved() {
        let without = info(false);
        let mut host = host();
        host.tab = Tab::Sequencer;
        for _ in 0..2 {
            host.fit_tab(&without);
            assert_eq!(host.tab, Tab::Sound);
            assert_eq!(host.tab_to_save(), Tab::Sequencer);
        }

        // Until the user goes somewhere else.
        for chosen in [Tab::Settings, Tab::Sound] {
            host.tab = chosen;
            host.fit_tab(&without);
            assert_eq!((host.tab, host.tab_to_save()), (chosen, chosen));
        }

        host.tab = Tab::Sequencer;
        host.fit_tab(&info(true));
        assert_eq!(host.tab, Tab::Sequencer);
        assert_eq!(host.tab_to_save(), Tab::Sequencer);
    }

    #[test]
    fn a_change_of_the_audio_waits_until_a_session_starts_with_it() {
        let mut host = host();
        assert!(!host.audio_pending());
        host.desktop.sample_rate = Some(96_000);
        assert!(host.audio_pending());

        // Nothing new while the old session plays.
        assert_eq!(host.follow_audio(AppliedAudioConfig::default()), None);
        assert!(host.audio_pending());

        let started = host.follow_audio(applied(1, Some(96_000), None));
        assert_eq!(started, Some(NewSession::First));
        assert!(!host.audio_pending());
        assert_eq!(host.audio.generation, 1);
        assert_eq!(host.follow_audio(applied(1, Some(96_000), None)), None);
    }

    #[test]
    fn only_a_restart_replaces_the_saved_rate() {
        let mut host = host();
        host.desktop.sample_rate = Some(96_000);
        let first = host.follow_audio(applied(1, Some(48_000), None));
        assert_eq!(first, Some(NewSession::First));
        assert_eq!(host.desktop.sample_rate, Some(96_000));
        assert!(!host.audio_pending());

        let next = host.follow_audio(applied(2, Some(44_100), None));
        assert_eq!(next, Some(NewSession::Restarted));
        assert_eq!(host.desktop.sample_rate, Some(44_100));
    }

    #[test]
    fn a_recovered_session_leaves_the_failed_choice_waiting() {
        let mut host = host();
        host.follow_audio(applied(1, None, None));
        host.desktop.audio_device = Some("Unplugged".into());
        let started = host.follow_audio(applied(2, None, Some("no such device")));
        assert_eq!(started, Some(NewSession::Recovered));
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

    fn info(sequencer: bool) -> InstrumentInfo {
        InstrumentInfo {
            name: "Synth",
            folder: "synth",
            sequencer,
            pads: 0,
            analysis_tabs: &[],
        }
    }

    fn host() -> HostState {
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        HostState::new(desktop)
    }
}
