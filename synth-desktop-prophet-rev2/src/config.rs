use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use synth_desktop_core::{
    config::{ConfigError, SettingsFile, instrument_dir},
    library::ui::BrowserSettings,
    viewport::WindowGeometry,
};

use crate::ui::{
    analysis::config::AnalysisConfig, app::Tab, params::Monitor, settings_view::Settings,
};

/// Folder under the config root that holds everything of this app.
pub const INSTRUMENT: &str = "prophet-rev2";

const CONFIG_FILE: &str = "config.json";

/// Everything the Rev2 app keeps in `prophet-rev2/config.json`: MIDI, the MCP
/// server, window layout and engine choices. The audio device and theme are
/// shared by every instrument app and live in `desktop.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rev2Config {
    pub active_tab: Tab,
    pub settings: Settings,
    pub filter_type: synth_core::dsp::FilterType,
    pub main_viewport: Option<WindowGeometry>,
    pub analysis_open: bool,
    pub analysis_viewport: Option<WindowGeometry>,
    pub analysis: AnalysisConfig,
    pub monitor: Monitor,
    /// Whether the computer keyboard plays notes.
    pub computer_keyboard: bool,
    /// Where the patch browser was left.
    pub browser: BrowserSettings,
}

pub type Config = SettingsFile<Rev2Config>;

/// The folder this app keeps its settings and patches in.
pub fn app_dir() -> Option<PathBuf> {
    instrument_dir(INSTRUMENT)
}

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
}
