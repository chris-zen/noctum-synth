use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use synth_desktop_core::{
    config::{ConfigError, SettingsFile, instrument_dir},
    host::{Tab, WindowSettings},
    library::ui::BrowserSettings,
    render::Monitor,
    viewport::WindowGeometry,
};

use crate::{
    audio_render::EngineOptions,
    ui::{
        analysis::{AnalysisTab, config::AnalysisConfig},
        settings_view::Settings,
    },
};

/// Folder under the config root that holds everything of the Rev2.
pub const INSTRUMENT: &str = "prophet-rev2";

const CONFIG_FILE: &str = "config.json";

/// Everything in `prophet-rev2/config.json`: MIDI, the MCP server, engine
/// choices, and how the app's window was left ([`WindowSettings`]). The audio
/// device and theme live in `desktop.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rev2Config {
    pub(crate) active_tab: Tab,
    pub(crate) settings: Settings,
    pub(crate) filter_type: synth_core::dsp::FilterType,
    pub(crate) main_viewport: Option<WindowGeometry>,
    pub(crate) analysis_open: bool,
    pub(crate) analysis_viewport: Option<WindowGeometry>,
    pub(crate) analysis: AnalysisConfig,
    pub(crate) monitor: Monitor,
    /// Whether the computer keyboard plays notes.
    pub(crate) computer_keyboard: bool,
    /// Where the patch browser was left.
    pub(crate) browser: BrowserSettings,
}

impl Rev2Config {
    /// How the window was left when this was saved.
    pub fn window_settings(&self) -> WindowSettings {
        WindowSettings {
            tab: self.active_tab,
            main_viewport: self.main_viewport,
            analysis_open: self.analysis_open,
            analysis_viewport: self.analysis_viewport,
            analysis_tab: self.analysis.active_tab.index(),
            real_time: self.analysis.real_time.clone(),
            monitor: self.monitor,
            computer_keyboard: self.computer_keyboard,
        }
    }

    pub(crate) fn set_window_settings(&mut self, window: WindowSettings) {
        self.active_tab = window.tab;
        self.main_viewport = window.main_viewport;
        self.analysis_open = window.analysis_open;
        self.analysis_viewport = window.analysis_viewport;
        self.analysis.active_tab = AnalysisTab::from_index(window.analysis_tab);
        self.analysis.real_time = window.real_time;
        self.monitor = window.monitor;
        self.computer_keyboard = window.computer_keyboard;
    }

    /// The engine these settings ask for, to start the audio with before there
    /// is a [`crate::Rev2`].
    pub fn engine_options(&self) -> EngineOptions {
        self.settings.engine_options(self.filter_type)
    }
}

pub type Config = SettingsFile<Rev2Config>;

/// The folder of the Rev2's settings and patches.
pub fn app_dir() -> Option<PathBuf> {
    instrument_dir(INSTRUMENT)
}

/// Reads the settings from the Rev2's folder, or starts from defaults when there
/// are none yet.
pub fn load() -> Result<Config, ConfigError> {
    let path = app_dir().ok_or(ConfigError::NoConfigDir)?.join(CONFIG_FILE);
    let mut config = Config::load(path)?;
    config.settings.midi.normalize();
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config saved by a build that has a filter model this one lacks.
    fn newer_filter_config() -> String {
        serde_json::json!({
            "active_tab": "Settings",
            "settings": { "control_divisor": 8 },
            "filter_type": "a_filter_from_a_newer_build",
            "analysis_open": true,
            "monitor": "both",
        })
        .to_string()
    }

    fn write_and_load(contents: &str) -> Config {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        std::fs::write(&path, contents).unwrap();
        Config::load(path).unwrap()
    }

    #[test]
    fn unknown_filter_falls_back_without_discarding_other_settings() {
        let config = write_and_load(&newer_filter_config());

        assert_eq!(config.filter_type, synth_core::dsp::FilterType::default());
        assert_eq!(config.settings.control_divisor, 8);
        assert!(config.analysis_open);
        assert_eq!(config.monitor, Monitor::Both);
        assert_eq!(
            config.unreadable_keys().collect::<Vec<_>>(),
            ["filter_type"]
        );
    }

    #[test]
    fn unreadable_entries_are_saved_back_unchanged() {
        let mut config = write_and_load(&newer_filter_config());
        config.monitor = Monitor::External;

        let saved: serde_json::Value = serde_json::from_str(&config.to_json().unwrap()).unwrap();

        assert_eq!(saved["filter_type"], "a_filter_from_a_newer_build");
        assert_eq!(saved["monitor"], "external");
        assert_eq!(saved["settings"]["control_divisor"], 8);
    }

    #[test]
    fn valid_config_has_nothing_unreadable() {
        let config = write_and_load(r#"{ "filter_type": "pass_through" }"#);

        assert_eq!(config.filter_type, synth_core::dsp::FilterType::PassThrough);
        assert_eq!(config.unreadable_keys().count(), 0);
    }

    #[test]
    fn rev2_config_holds_no_device_or_theme_settings() {
        let saved = serde_json::to_string(&Rev2Config::default()).unwrap();

        for key in [
            "audio_device",
            "audio_input",
            "audio_output_pairs",
            "dark_theme",
        ] {
            assert!(!saved.contains(key), "{key} belongs in desktop.json");
        }
        assert!(saved.contains("\"midi\""));
    }
    /// A file from before the app was a crate of its own, with a view of each kind
    /// changed.
    #[test]
    fn the_window_settings_keep_their_places_in_the_file() {
        let mut old = serde_json::to_value(Rev2Config::default()).unwrap();
        old["active_tab"] = "Parameters".into();
        old["analysis_open"] = true.into();
        old["main_viewport"] = serde_json::json!({ "x": 1.0, "y": 2.0, "w": 900.0, "h": 700.0 });
        old["monitor"] = "external".into();
        old["computer_keyboard"] = true.into();
        old["analysis"]["active_tab"] = "FilterDesign".into();
        old["analysis"]["real_time"]["fft"]["fft_size"] = 1024.into();
        old["analysis"]["osc_design"]["show_dots"] = true.into();
        let mut config = write_and_load(&old.to_string());

        let window = config.window_settings();
        assert_eq!(window.tab, Tab::Sound);
        assert_eq!(window.analysis_tab, 2);
        assert_eq!(window.real_time.fft.fft_size, 1024);
        assert_eq!(window.monitor, Monitor::External);

        // Its own empty places first, so that only what is put back counts.
        config.set_window_settings(WindowSettings::default());
        config.set_window_settings(window);
        let saved: serde_json::Value = serde_json::from_str(&config.to_json().unwrap()).unwrap();
        assert_eq!(saved, old);
    }

    #[test]
    fn an_analysis_view_that_is_not_there_opens_the_first() {
        for index in 0..3 {
            assert_eq!(AnalysisTab::from_index(index).index(), index);
        }
        assert_eq!(AnalysisTab::from_index(7), AnalysisTab::RealTime);
    }
}
