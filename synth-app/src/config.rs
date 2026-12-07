use std::{fmt, path::PathBuf, sync::OnceLock};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::ui::{
    analysis::{AnalysisTab, config::AnalysisConfig},
    app::Tab,
    settings_view::Settings,
    viewport::WindowGeometry,
};

const APP_NAME_FOLDER: &str = "Noctum";
const CONFIG_FILE: &str = "config.json";

/// Folder chosen with `--config`, set once at startup.
static CONFIG_DIR_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Makes [`config_dir`] return `dir` for the rest of the run, so several
/// copies of the app (for example one per git worktree) keep separate settings
/// and patches. Only the first call has an effect.
pub fn override_config_dir(dir: PathBuf) {
    let _ = CONFIG_DIR_OVERRIDE.set(dir);
}

/// Folder holding `config.json`, the autosaved `patch.json`, `patches/` and
/// `captures/`.
pub(crate) fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = CONFIG_DIR_OVERRIDE.get() {
        return Some(dir.clone());
    }
    ProjectDirs::from("", "", APP_NAME_FOLDER).map(|dirs| dirs.config_dir().to_path_buf())
}

#[derive(Debug)]
pub enum ConfigError {
    NoConfigDir,
    Io(std::io::Error),
    Parse(serde_json::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoConfigDir => write!(f, "could not determine a config directory"),
            Self::Io(e) => write!(f, "failed to read config file: {e}"),
            Self::Parse(e) => write!(f, "failed to parse config file: {e}"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(skip)]
    path: PathBuf,
    /// Top-level entries this build could not read, such as a setting written
    /// by a newer build. They run on defaults here and are saved back untouched.
    #[serde(skip)]
    unreadable: serde_json::Map<String, serde_json::Value>,
    pub active_tab: Tab,
    pub settings: Settings,
    #[serde(default)]
    pub filter_type: synth_core::dsp::FilterType,
    pub main_viewport: Option<WindowGeometry>,
    pub analysis_open: bool,
    pub analysis_viewport: Option<WindowGeometry>,
    #[serde(default)]
    pub analysis: AnalysisConfig,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub input_enabled: bool,
    #[serde(default, skip_serializing, rename = "analysis_tab")]
    analysis_tab_legacy: Option<AnalysisTab>,
}

impl Config {
    pub fn try_new() -> Result<Self, ConfigError> {
        let path = config_dir()
            .ok_or(ConfigError::NoConfigDir)?
            .join(CONFIG_FILE);

        let mut config = match std::fs::read_to_string(&path) {
            Ok(contents) => Self::parse(&contents)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => return Err(ConfigError::Io(err)),
        };
        config.path = path;
        if let Some(tab) = config.analysis_tab_legacy.take() {
            config.analysis.active_tab = tab;
        }
        config.settings.migrate_legacy_midi_port();
        Ok(config)
    }

    /// Reads a config file. Another build may have saved values this one does
    /// not know, such as a filter model added on a different branch. Rather than
    /// refusing to start, entries that fail to read fall back to their defaults
    /// and stay in the file as they were.
    fn parse(contents: &str) -> Result<Self, ConfigError> {
        let error = match serde_json::from_str::<Self>(contents) {
            Ok(config) => return Ok(config),
            Err(error) => error,
        };
        let Ok(serde_json::Value::Object(entries)) = serde_json::from_str(contents) else {
            return Err(ConfigError::Parse(error));
        };

        let mut readable = serde_json::Map::new();
        let mut unreadable = serde_json::Map::new();
        for (key, value) in entries {
            let alone = serde_json::Map::from_iter([(key.clone(), value.clone())]);
            match serde_json::from_value::<Self>(serde_json::Value::Object(alone)) {
                Ok(_) => readable.insert(key, value),
                Err(error) => {
                    eprintln!(
                        "Config: ignoring unreadable \"{key}\", kept as is in the file: {error}"
                    );
                    unreadable.insert(key, value)
                }
            };
        }
        let mut config: Self = serde_json::from_value(serde_json::Value::Object(readable))
            .map_err(ConfigError::Parse)?;
        config.unreadable = unreadable;
        Ok(config)
    }

    fn to_json(&self) -> Option<String> {
        let mut value = serde_json::to_value(self).ok()?;
        if let serde_json::Value::Object(entries) = &mut value {
            for (key, raw) in &self.unreadable {
                entries.insert(key.clone(), raw.clone());
            }
        }
        serde_json::to_string_pretty(&value).ok()
    }

    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Some(serialized) = self.to_json() {
            let _ = std::fs::write(&self.path, serialized);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config saved by a build that has a filter model this one lacks.
    fn newer_filter_config() -> String {
        let mut settings = serde_json::to_value(Settings::default()).unwrap();
        settings["sample_rate"] = 96_000.into();
        serde_json::json!({
            "active_tab": "Settings",
            "settings": settings,
            "filter_type": "a_filter_from_a_newer_build",
            "analysis_open": true,
            "muted": true,
        })
        .to_string()
    }

    #[test]
    fn unknown_filter_falls_back_without_discarding_other_settings() {
        let config = Config::parse(&newer_filter_config()).unwrap();

        assert_eq!(config.filter_type, synth_core::dsp::FilterType::default());
        assert_eq!(config.settings.sample_rate, Some(96_000));
        assert!(config.analysis_open);
        assert!(config.muted);
        assert!(config.unreadable.contains_key("filter_type"));
        assert_eq!(config.unreadable.len(), 1);
    }

    #[test]
    fn unreadable_entries_are_saved_back_unchanged() {
        let mut config = Config::parse(&newer_filter_config()).unwrap();
        config.muted = false;

        let saved: serde_json::Value = serde_json::from_str(&config.to_json().unwrap()).unwrap();

        assert_eq!(saved["filter_type"], "a_filter_from_a_newer_build");
        assert_eq!(saved["muted"], false);
        assert_eq!(saved["settings"]["sample_rate"], 96_000);
    }

    #[test]
    fn valid_config_has_nothing_unreadable() {
        let config = Config::parse(r#"{ "filter_type": "pass_through" }"#).unwrap();

        assert_eq!(config.filter_type, synth_core::dsp::FilterType::PassThrough);
        assert!(config.unreadable.is_empty());
    }

    #[test]
    fn invalid_json_is_still_an_error() {
        assert!(matches!(
            Config::parse("{ not json"),
            Err(ConfigError::Parse(_))
        ));
    }
}
