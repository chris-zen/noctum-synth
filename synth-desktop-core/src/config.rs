//! Where the apps keep their settings and patches.
//!
//! The config root holds `desktop.json`, the settings every instrument app
//! shares (audio devices, theme), and one folder per instrument for the rest.

use std::{
    collections::BTreeMap,
    fmt,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use synth_core::midi::clock::MidiClockMode;

use crate::{audio::AudioConfig, midi::MidiInputEntry};

const APP_NAME_FOLDER: &str = "Noctum";

/// Folder chosen with `--config`, set once at startup.
static CONFIG_ROOT_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Makes [`config_root`] return `dir` for the rest of the run, so several
/// copies of an app (for example one per git worktree) keep separate settings
/// and patches. Only the first call has an effect.
pub fn override_config_root(dir: PathBuf) {
    let _ = CONFIG_ROOT_OVERRIDE.set(dir);
}

/// The folder every setting lives under: the `--config` folder if one was
/// given, else the platform's config folder for the app suite.
pub fn config_root() -> Option<PathBuf> {
    if let Some(dir) = CONFIG_ROOT_OVERRIDE.get() {
        return Some(dir.clone());
    }
    ProjectDirs::from("", "", APP_NAME_FOLDER).map(|dirs| dirs.config_dir().to_path_buf())
}

/// The folder an instrument app keeps its own settings and patches in, named
/// after the instrument (for example `prophet-rev2`).
pub fn instrument_dir(name: &str) -> Option<PathBuf> {
    config_root().map(|root| root.join(name))
}

const DESKTOP_FILE: &str = "desktop.json";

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

/// A settings file on disk, read and written as JSON.
///
/// Another build may have saved values this one does not know, such as a
/// setting added on a different branch. Rather than refusing to start, the
/// entries that fail to read fall back to their defaults and stay in the file
/// as they were. `T` must default every field it has (`#[serde(default)]`).
pub struct SettingsFile<T> {
    path: PathBuf,
    /// Top-level entries this build could not read. They run on defaults here
    /// and are saved back untouched.
    unreadable: serde_json::Map<String, serde_json::Value>,
    value: T,
    /// What the file holds after the last successful save, so an unchanged
    /// file is not written again.
    saved: Option<String>,
}

impl<T> Deref for SettingsFile<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for SettingsFile<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T: Default + Serialize + DeserializeOwned> SettingsFile<T> {
    /// Reads `path`, or starts from defaults when the file does not exist yet.
    pub fn load(path: PathBuf) -> Result<Self, ConfigError> {
        let (value, unreadable) = match std::fs::read_to_string(&path) {
            Ok(contents) => Self::parse(&contents)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                (T::default(), serde_json::Map::new())
            }
            Err(err) => return Err(ConfigError::Io(err)),
        };
        Ok(Self {
            path,
            unreadable,
            value,
            saved: None,
        })
    }

    /// Starts from `value` without reading anything, to be saved at `path`.
    pub fn new(path: PathBuf, value: T) -> Self {
        Self {
            path,
            unreadable: serde_json::Map::new(),
            value,
            saved: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Names of the entries kept as they were in the file because this build
    /// could not read them.
    pub fn unreadable_keys(&self) -> impl Iterator<Item = &str> {
        self.unreadable.keys().map(String::as_str)
    }

    fn parse(
        contents: &str,
    ) -> Result<(T, serde_json::Map<String, serde_json::Value>), ConfigError> {
        let error = match serde_json::from_str::<T>(contents) {
            Ok(value) => return Ok((value, serde_json::Map::new())),
            Err(error) => error,
        };
        let Ok(serde_json::Value::Object(entries)) = serde_json::from_str(contents) else {
            return Err(ConfigError::Parse(error));
        };

        let mut readable = serde_json::Map::new();
        let mut unreadable = serde_json::Map::new();
        for (key, value) in entries {
            let alone = serde_json::Map::from_iter([(key.clone(), value.clone())]);
            match serde_json::from_value::<T>(serde_json::Value::Object(alone)) {
                Ok(_) => readable.insert(key, value),
                Err(error) => {
                    eprintln!(
                        "Config: ignoring unreadable \"{key}\", kept as is in the file: {error}"
                    );
                    unreadable.insert(key, value)
                }
            };
        }
        let value = serde_json::from_value(serde_json::Value::Object(readable))
            .map_err(ConfigError::Parse)?;
        Ok((value, unreadable))
    }

    pub fn to_json(&self) -> Option<String> {
        let mut value = serde_json::to_value(&self.value).ok()?;
        if let serde_json::Value::Object(entries) = &mut value {
            for (key, raw) in &self.unreadable {
                entries.insert(key.clone(), raw.clone());
            }
        }
        serde_json::to_string_pretty(&value).ok()
    }

    /// Writes the file if anything changed since the last save. The new
    /// contents are written beside the file and renamed over it, so a crash
    /// halfway never leaves a truncated settings file that stops the app from
    /// starting.
    pub fn save(&mut self) {
        let Some(serialized) = self.to_json() else {
            return;
        };
        if self.saved.as_deref() == Some(serialized.as_str()) {
            return;
        }
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut temporary = self.path.clone().into_os_string();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        if std::fs::write(&temporary, &serialized).is_ok()
            && std::fs::rename(&temporary, &self.path).is_ok()
        {
            self.saved = Some(serialized);
        }
    }
}

/// Settings every instrument app shares: which audio device to use and how the
/// window looks. They live in `desktop.json` at the config root.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    pub audio_device: Option<String>,
    /// Stereo pair played on each output device, by device name.
    pub audio_output_pairs: BTreeMap<String, u16>,
    pub audio_input: Option<String>,
    /// Stereo pair captured from each input device, by device name.
    pub audio_input_pairs: BTreeMap<String, u16>,
    pub sample_rate: Option<u32>,
    pub dark_theme: bool,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            audio_device: None,
            audio_output_pairs: BTreeMap::new(),
            audio_input: None,
            audio_input_pairs: BTreeMap::new(),
            sample_rate: None,
            dark_theme: true,
        }
    }
}

impl DesktopSettings {
    /// Reads `desktop.json` from the config root.
    pub fn load() -> Result<SettingsFile<Self>, ConfigError> {
        let path = config_root()
            .ok_or(ConfigError::NoConfigDir)?
            .join(DESKTOP_FILE);
        SettingsFile::load(path)
    }

    /// Audio configuration described by these settings, with the choices of
    /// the application that the host hands back untouched.
    pub fn audio_config<O>(&self, options: O) -> AudioConfig<O> {
        AudioConfig {
            output_device: self.audio_device.clone(),
            output_pair: self.output_pair(),
            input_device: self.audio_input.clone(),
            input_pair: self.input_pair(),
            sample_rate: self.sample_rate,
            options,
        }
    }

    /// Stereo pair of the selected output device; 0 is outputs 1+2.
    pub fn output_pair(&self) -> u16 {
        self.output_pair_for(self.audio_device.as_deref())
    }

    /// Stereo pair last chosen for output `device`.
    pub fn output_pair_for(&self, device: Option<&str>) -> u16 {
        saved_pair(&self.audio_output_pairs, device)
    }

    /// Chooses the stereo pair of the selected output device.
    pub fn set_output_pair(&mut self, pair: u16) {
        if let Some(device) = &self.audio_device {
            self.audio_output_pairs.insert(device.clone(), pair);
        }
    }

    /// Stereo pair of the selected input device; 0 is inputs 1+2.
    pub fn input_pair(&self) -> u16 {
        self.input_pair_for(self.audio_input.as_deref())
    }

    /// Stereo pair last chosen for input `device`.
    pub fn input_pair_for(&self, device: Option<&str>) -> u16 {
        saved_pair(&self.audio_input_pairs, device)
    }

    /// Chooses the stereo pair of the selected input device.
    pub fn set_input_pair(&mut self, pair: u16) {
        if let Some(device) = &self.audio_input {
            self.audio_input_pairs.insert(device.clone(), pair);
        }
    }
}

fn saved_pair(pairs: &BTreeMap<String, u16>, device: Option<&str>) -> u16 {
    device
        .and_then(|device| pairs.get(device))
        .copied()
        .unwrap_or(0)
}

/// MIDI choices an instrument app keeps in its own folder, since each
/// instrument listens to its own controllers.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiSettings {
    pub inputs: Vec<MidiInputEntry>,
    pub output_port: Option<String>,
    /// Zero-based MIDI channel used for outgoing messages; 0 is channel 1.
    pub output_channel: u8,
    pub clock_mode: MidiClockMode,
    pub clock_source: Option<String>,
    pub output_clock_mode: MidiClockMode,
}

impl MidiSettings {
    /// Drops choices that cannot hold: a clock source that is not one of the
    /// inputs, an output channel above 16, and clock modes the app does not offer.
    pub fn normalize(&mut self) {
        if self
            .clock_source
            .as_ref()
            .is_some_and(|source| !self.inputs.iter().any(|entry| entry.port == *source))
        {
            self.clock_source = None;
        }
        self.clock_mode = match self.clock_mode {
            MidiClockMode::Off | MidiClockMode::Slave | MidiClockMode::Master => self.clock_mode,
            MidiClockMode::SlaveThru | MidiClockMode::SlaveNoStartStop => MidiClockMode::Slave,
        };
        if !self.output_clock_mode.is_supported() {
            self.output_clock_mode = MidiClockMode::Off;
        }
        self.output_channel = self.output_channel.min(15);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Sample {
        name: String,
        count: u32,
        mode: Mode,
    }

    #[derive(Default, Serialize, Deserialize, PartialEq, Debug)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        #[default]
        Plain,
        Fancy,
    }

    fn file(contents: &str) -> SettingsFile<Sample> {
        let (value, unreadable) = SettingsFile::<Sample>::parse(contents).unwrap();
        SettingsFile {
            path: PathBuf::new(),
            unreadable,
            value,
            saved: None,
        }
    }

    #[test]
    fn unknown_value_falls_back_without_discarding_other_settings() {
        let file = file(r#"{ "name": "a", "count": 3, "mode": "from_a_newer_build" }"#);

        assert_eq!(file.mode, Mode::Plain);
        assert_eq!((file.name.as_str(), file.count), ("a", 3));
        assert_eq!(file.unreadable_keys().collect::<Vec<_>>(), ["mode"]);
    }

    #[test]
    fn unreadable_entries_are_saved_back_unchanged() {
        let mut file = file(r#"{ "count": 3, "mode": "from_a_newer_build" }"#);
        file.count = 4;

        let saved: serde_json::Value = serde_json::from_str(&file.to_json().unwrap()).unwrap();

        assert_eq!(saved["mode"], "from_a_newer_build");
        assert_eq!(saved["count"], 4);
    }

    #[test]
    fn valid_file_has_nothing_unreadable() {
        let file = file(r#"{ "mode": "fancy" }"#);

        assert_eq!(file.mode, Mode::Fancy);
        assert_eq!(file.unreadable_keys().count(), 0);
    }

    #[test]
    fn invalid_json_is_still_an_error() {
        assert!(matches!(
            SettingsFile::<Sample>::parse("{ not json"),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn a_missing_file_starts_from_defaults_and_save_creates_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("desktop.json");

        let mut settings = SettingsFile::<DesktopSettings>::load(path.clone()).unwrap();
        assert!(settings.dark_theme);
        assert!(!path.exists());

        settings.sample_rate = Some(96_000);
        settings.save();

        let reloaded = SettingsFile::<DesktopSettings>::load(path).unwrap();
        assert_eq!(reloaded.sample_rate, Some(96_000));
    }

    #[test]
    fn an_unchanged_file_is_not_written_again_and_no_temporary_file_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        let mut settings = SettingsFile::<DesktopSettings>::load(path.clone()).unwrap();
        settings.save();
        std::fs::write(&path, "edited by hand").unwrap();

        settings.save();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited by hand");

        settings.sample_rate = Some(48_000);
        settings.save();
        assert!(std::fs::read_to_string(&path).unwrap().contains("48000"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn desktop_and_midi_settings_share_no_keys() {
        let desktop = serde_json::to_value(DesktopSettings::default()).unwrap();
        let midi = serde_json::to_value(MidiSettings::default()).unwrap();

        for key in desktop.as_object().unwrap().keys() {
            assert!(midi.get(key).is_none(), "{key} is in both");
        }
    }

    #[test]
    fn input_pair_is_remembered_per_device() {
        let mut settings = DesktopSettings {
            audio_input: Some("Scarlett".into()),
            ..DesktopSettings::default()
        };
        settings.set_input_pair(2);
        settings.audio_input = Some("Push 3".into());
        assert_eq!(settings.input_pair(), 0);
        settings.set_input_pair(1);

        let json = serde_json::to_string(&settings).unwrap();
        let mut restored: DesktopSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.input_pair(), 1);
        restored.audio_input = Some("Scarlett".into());
        assert_eq!(restored.input_pair(), 2);
    }

    #[test]
    fn output_and_input_pairs_are_remembered_separately() {
        let mut settings = DesktopSettings {
            audio_device: Some("Scarlett".into()),
            audio_input: Some("Scarlett".into()),
            ..DesktopSettings::default()
        };
        settings.set_output_pair(3);
        settings.set_input_pair(1);

        let json = serde_json::to_string(&settings).unwrap();
        let restored: DesktopSettings = serde_json::from_str(&json).unwrap();

        assert_eq!((restored.output_pair(), restored.input_pair()), (3, 1));
    }

    #[test]
    fn a_device_without_a_saved_pair_uses_the_first_pair() {
        let settings: DesktopSettings =
            serde_json::from_str(r#"{ "audio_device": "Scarlett", "audio_input": "Scarlett" }"#)
                .unwrap();

        assert_eq!((settings.output_pair(), settings.input_pair()), (0, 0));
    }

    #[test]
    fn midi_settings_without_an_output_channel_send_on_the_first() {
        let settings: MidiSettings = serde_json::from_str(r#"{ "output_port": "Rev2" }"#).unwrap();

        assert_eq!(settings.output_channel, 0);
    }

    #[test]
    fn output_channel_roundtrips_and_is_clamped() {
        let mut settings = MidiSettings {
            output_channel: 9,
            ..MidiSettings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let restored: MidiSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.output_channel, 9);

        settings.output_channel = 200;
        settings.normalize();
        assert_eq!(settings.output_channel, 15);
    }

    #[test]
    fn normalize_drops_modes_and_sources_that_cannot_hold() {
        let mut settings = MidiSettings {
            clock_mode: MidiClockMode::SlaveNoStartStop,
            output_clock_mode: MidiClockMode::Master,
            clock_source: Some("Gone".into()),
            ..MidiSettings::default()
        };

        settings.normalize();

        assert_eq!(settings.clock_mode, MidiClockMode::Slave);
        assert_eq!(settings.output_clock_mode, MidiClockMode::Off);
        assert_eq!(settings.clock_source, None);
    }
}
