use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use synth_desktop_core::{
    config::{ConfigError, Entries, SettingsFile, instrument_dir},
    library::ui::BrowserSettings,
};

use crate::{
    audio_render::EngineOptions,
    ui::{analysis::config::AnalysisConfig, settings_view::Settings},
};

/// Folder under the config root that holds everything of the Rev2.
pub const INSTRUMENT: &str = "prophet-rev2";

const CONFIG_FILE: &str = "config.json";

/// Where entries of `desktop.json` were in this file, besides MIDI.
const MOVED: [(&str, &str); 8] = [
    ("tab", "/active_tab"),
    ("main_viewport", "/main_viewport"),
    ("analysis_open", "/analysis_open"),
    ("analysis_viewport", "/analysis_viewport"),
    ("analysis_real_time", "/analysis/real_time"),
    ("monitor", "/monitor"),
    ("computer_keyboard", "/computer_keyboard"),
    ("mcp", "/settings/mcp"),
];
/// The names `/analysis/active_tab` had, by the number it has now.
const ANALYSIS_TABS: [&str; 3] = ["RealTime", "OscDesign", "FilterDesign"];
/// Entries of `/settings/midi` that are the output's now.
const OUTPUT: [(&str, &str); 3] = [
    ("port", "output_port"),
    ("channel", "output_channel"),
    ("clock_mode", "output_clock_mode"),
];

/// Everything in `prophet-rev2/config.json`: engine choices, and how the Rev2's
/// views were left. What is the app's is in `desktop.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rev2Config {
    pub(crate) settings: Settings,
    pub(crate) filter_type: synth_core::dsp::FilterType,
    pub(crate) analysis: AnalysisConfig,
    /// Where the patch browser was left.
    pub(crate) browser: BrowserSettings,
}

impl Rev2Config {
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

/// Reads the settings from the Rev2's folder in the config root `root`, or starts
/// from defaults when there are none yet.
pub fn load(root: &Path) -> Result<Config, ConfigError> {
    Config::load(root.join(INSTRUMENT).join(CONFIG_FILE))
}

/// The settings of the app that this file had before `desktop.json` did, in the
/// form they have there: for
/// [`synth_desktop_core::config::DesktopSettings::load`]. They stay here as they
/// are, so that an older build starts with them.
pub fn app_settings(config: &Config) -> Entries {
    let old = Value::Object(config.unused());
    let mut entries: Entries = MOVED
        .into_iter()
        .filter_map(|(name, place)| Some((name.to_owned(), old.pointer(place)?.clone())))
        .collect();
    if let Some(tab) = old.pointer("/analysis/active_tab")
        && let Some(index) = ANALYSIS_TABS.iter().position(|name| tab == name)
    {
        entries.insert("analysis_tab".to_owned(), index.into());
    }
    if let Some(Value::Object(midi)) = old.pointer("/settings/midi") {
        entries.insert("midi".to_owned(), app_midi(midi.clone()));
    }
    entries
}

fn app_midi(mut midi: Map<String, Value>) -> Value {
    let output: Map<_, _> = OUTPUT
        .into_iter()
        .filter_map(|(name, old)| Some((name.to_owned(), midi.remove(old)?)))
        .collect();
    midi.insert("outputs".to_owned(), json!({ INSTRUMENT: output }));
    Value::Object(midi)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use synth_core::{dsp::FilterType, midi::clock::MidiClockMode};
    use synth_desktop_core::{config::DesktopSettings, host::Tab, render::Monitor};

    use super::*;

    /// As the last build wrote it that had the settings of the app in this file,
    /// each of them changed.
    const WITH_APP_SETTINGS: &str = include_str!("fixtures/config-with-app-settings.json");

    /// A config saved by a build that has a filter model this one lacks.
    const NEWER_FILTER: &str = r#"{
        "settings": { "control_divisor": 8 },
        "filter_type": "a_filter_from_a_newer_build",
        "browser": { "height": 300.0 }
    }"#;

    #[test]
    fn unknown_filter_falls_back_without_discarding_other_settings() {
        let config = Root::with(NEWER_FILTER).config();

        assert_eq!(config.filter_type, FilterType::default());
        assert_eq!(config.settings.control_divisor, 8);
        assert_eq!(config.browser.height, 300.0);
        assert_eq!(
            config.unreadable_keys().collect::<Vec<_>>(),
            ["filter_type"]
        );
    }

    #[test]
    fn unreadable_entries_are_saved_back_unchanged() {
        let root = Root::with(NEWER_FILTER);
        let mut config = root.config();
        config.browser.height = 200.0;
        config.save();

        let saved = root.saved();
        assert_eq!(saved["filter_type"], "a_filter_from_a_newer_build");
        assert_eq!(saved["browser"]["height"], 200.0);
        assert_eq!(saved["settings"]["control_divisor"], 8);
    }

    #[test]
    fn valid_config_has_nothing_unreadable() {
        let config = Root::with(r#"{ "filter_type": "pass_through" }"#).config();

        assert_eq!(config.filter_type, FilterType::PassThrough);
        assert_eq!(config.unreadable_keys().count(), 0);
    }

    #[test]
    fn rev2_config_holds_no_setting_of_the_app() {
        let root = Root::new();
        root.config().save();
        let saved = root.saved().to_string();

        for key in [
            "audio_device",
            "audio_input",
            "audio_output_pairs",
            "dark_theme",
            "midi",
            "mcp",
            "active_tab",
            "main_viewport",
            "real_time",
            "monitor",
            "computer_keyboard",
        ] {
            assert!(!saved.contains(key), "{key} belongs in desktop.json");
        }
    }

    #[test]
    fn the_first_start_takes_the_settings_of_the_app_along() {
        let root = Root::with(WITH_APP_SETTINGS);
        let (config, desktop) = root.start();

        let window = &desktop.window;
        assert_eq!(window.tab, Tab::Sound);
        assert_eq!(window.main_viewport.unwrap().h, 800.5);
        assert!(window.analysis_open);
        assert_eq!(window.analysis_viewport.unwrap().w, 600.0);
        assert_eq!(window.analysis_tab, 2);
        assert_eq!(window.real_time.fft.fft_size, 1024);
        assert_eq!(window.monitor, Monitor::Both);
        assert!(window.computer_keyboard);

        let midi = &desktop.midi;
        let ports: Vec<_> = midi.inputs.iter().map(|entry| &entry.port).collect();
        assert_eq!(ports, ["Keys", "Clock Box"]);
        assert!(midi.inputs[0].forward);
        assert_eq!(midi.inputs[0].channel, Some(3));
        assert_eq!(midi.clock_mode, MidiClockMode::Slave);
        assert_eq!(midi.clock_source.as_deref(), Some("Clock Box"));
        let output = midi.output(INSTRUMENT);
        assert_eq!(output.port.as_deref(), Some("Rev2"));
        assert_eq!(output.channel, 4);
        assert_eq!(output.clock_mode, MidiClockMode::SlaveNoStartStop);

        let mcp = &desktop.mcp;
        assert!(mcp.enabled && mcp.allow_overwrite_patches && !mcp.allow_lan);
        assert_eq!((mcp.port, mcp.max_render_seconds), (7500, 33));
        assert!(mcp.auth_token == "not-a-real-token", "another token");

        assert_eq!(config.settings.multi_mode_channel, Some(2));
        assert_eq!(config.filter_type, FilterType::PassThrough);
    }

    #[test]
    fn an_older_build_finds_the_settings_of_the_app_as_it_left_them() {
        let root = Root::with(WITH_APP_SETTINGS);
        let old: Value = serde_json::from_str(WITH_APP_SETTINGS).unwrap();
        let (mut config, mut desktop) = root.start();
        config.save();
        assert!(root.saved() == old, "saving changed what it did not own");

        desktop.window.monitor = Monitor::Off;
        desktop.mcp.port = 7600;
        desktop.midi.inputs.clear();
        desktop.save();
        config.settings.control_divisor = 2;
        config.save();
        let mut expected = old;
        expected["settings"]["control_divisor"] = 2.into();
        assert!(root.saved() == expected, "another entry changed");
    }

    #[test]
    fn an_older_build_changes_nothing_for_this_one() {
        let root = Root::with(WITH_APP_SETTINGS);
        let (_, mut desktop) = root.start();
        desktop.window.monitor = Monitor::Off;
        desktop.save();

        root.write(&WITH_APP_SETTINGS.replace("\"both\"", "\"external\""));
        // It knows none of the new entries and does not keep them.
        std::fs::write(root.0.path().join("desktop.json"), "{}").unwrap();

        let (_, desktop) = root.start();
        assert_eq!(desktop.window.monitor, Monitor::Off);
        assert_eq!(desktop.midi.inputs.len(), 2);
    }

    #[test]
    fn an_entry_from_another_build_stops_no_other_from_being_copied() {
        let mut old: Value = serde_json::from_str(WITH_APP_SETTINGS).unwrap();
        old["settings"]["reverb_algorithm"] = "a_newer_one".into();
        old["monitor"] = "headphones".into();
        old["analysis"]["active_tab"] = "Phase".into();
        let root = Root::with(&old.to_string());

        let (mut config, mut desktop) = root.start();
        assert_eq!(config.unreadable_keys().collect::<Vec<_>>(), ["settings"]);
        assert_eq!(desktop.midi.inputs.len(), 2);
        assert_eq!(desktop.mcp.port, 7500);
        assert_eq!(desktop.window.monitor, Monitor::default());
        assert_eq!(desktop.window.analysis_tab, 0);
        assert!(desktop.window.computer_keyboard);

        config.save();
        desktop.save();
        assert!(root.saved() == old, "another entry changed");
        let (_, desktop) = root.start();
        assert_eq!(desktop.unreadable_keys().collect::<Vec<_>>(), ["monitor"]);
    }

    #[test]
    fn a_damaged_file_stops_the_start_and_is_left_alone() {
        let root = Root::with(&WITH_APP_SETTINGS[..1000]);
        assert!(load(root.0.path()).is_err());
        let left = std::fs::read_to_string(root.path()).unwrap();
        assert!(left == WITH_APP_SETTINGS[..1000], "the file changed");
        assert!(!root.0.path().join("desktop.json").exists());
    }

    /// A config root in a temporary folder.
    struct Root(TempDir);

    impl Root {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn with(contents: &str) -> Self {
            let root = Self::new();
            root.write(contents);
            root
        }

        fn write(&self, contents: &str) {
            std::fs::create_dir_all(self.path().parent().unwrap()).unwrap();
            std::fs::write(self.path(), contents).unwrap();
        }

        fn path(&self) -> PathBuf {
            self.0.path().join(INSTRUMENT).join(CONFIG_FILE)
        }

        fn config(&self) -> Config {
            load(self.0.path()).unwrap()
        }

        /// Reads the settings as the app does.
        fn start(&self) -> (Config, SettingsFile<DesktopSettings>) {
            let config = self.config();
            let desktop = DesktopSettings::load(self.0.path(), app_settings(&config)).unwrap();
            (config, desktop)
        }

        fn saved(&self) -> Value {
            serde_json::from_str(&std::fs::read_to_string(self.path()).unwrap()).unwrap()
        }
    }
}
