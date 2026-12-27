//! Where the apps keep their settings and patches.
//!
//! The config root holds `desktop.json`, the settings every instrument app
//! shares (audio devices, theme), and one folder per instrument for the rest.

use std::{
    collections::BTreeMap,
    fmt,
    fs::{File, OpenOptions},
    io::{self, Write as _},
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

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

/// The entries of a settings file, by name.
pub type Entries = serde_json::Map<String, Value>;

/// Why the settings cannot be read, with the file at fault.
#[derive(Debug)]
pub enum ConfigError {
    NoConfigDir,
    Io(PathBuf, io::Error),
    Parse(PathBuf, serde_json::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoConfigDir => write!(f, "could not determine a config directory"),
            Self::Io(path, e) => write!(f, "failed to read {}: {e}", path.display()),
            Self::Parse(path, e) => write!(f, "failed to parse {}: {e}", path.display()),
        }
    }
}

impl std::error::Error for ConfigError {}

/// A settings file on disk, read and written as JSON.
///
/// Another build may have saved what this one does not know: a value such as a
/// setting's choice from a different branch, or an entry that has no field here.
/// Rather than refusing to start, the entries that fail to read fall back to
/// their defaults, and both kinds stay in the file as they were. `T` must default
/// every field it has (`#[serde(default)]`).
///
/// A file that is no JSON object is an error, so that nothing is saved over it.
pub struct SettingsFile<T> {
    path: PathBuf,
    /// Top-level entries this build could not read. They run on defaults here
    /// and are saved back untouched.
    unreadable: Entries,
    /// Entries this build has no field for, at any depth of objects within
    /// objects, also saved back.
    unknown: Entries,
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
        let entries = read_entries(&path)?;
        Self::from_entries(path, entries)
    }

    /// Starts from `value` without reading anything, to be saved at `path`.
    pub fn new(path: PathBuf, value: T) -> Self {
        Self {
            path,
            unreadable: Entries::new(),
            unknown: Entries::new(),
            value,
            saved: None,
        }
    }

    fn from_entries(path: PathBuf, entries: Entries) -> Result<Self, ConfigError> {
        let mut unreadable = Entries::new();
        let mut readable = entries;
        let value = match from_entries(&readable) {
            Ok(value) => value,
            Err(_) => {
                for (key, value) in std::mem::take(&mut readable) {
                    let alone = Entries::from_iter([(key.clone(), value.clone())]);
                    match from_entries::<T>(&alone) {
                        Ok(_) => readable.insert(key, value),
                        Err(error) => {
                            eprintln!(
                                "Config: ignoring unreadable \"{key}\", kept as is in the file: {error}"
                            );
                            unreadable.insert(key, value)
                        }
                    };
                }
                from_entries(&readable).map_err(|error| ConfigError::Parse(path.clone(), error))?
            }
        };
        let unknown = missing_from(&readable, &to_entries(&value).unwrap_or_default());
        Ok(Self {
            path,
            unreadable,
            unknown,
            value,
            saved: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Names of the entries kept as they were in the file because this build
    /// could not read them.
    pub fn unreadable_keys(&self) -> impl Iterator<Item = &str> {
        self.unreadable.keys().map(String::as_str)
    }

    pub fn to_json(&self) -> Option<String> {
        let mut entries = to_entries(&self.value)?;
        for (key, unknown) in &self.unknown {
            let mut with_unknown = entries.get(key).cloned();
            insert_missing(&mut with_unknown, unknown);
            // Where a field has got a new name or a choice another shape, the old
            // entry beside the new one would be in the way of reading it.
            let alone = with_unknown.map(|value| Entries::from_iter([(key.clone(), value)]));
            let read = alone.as_ref().and_then(|e| from_entries::<T>(e).ok());
            let again = read.and_then(|read| to_entries(&read));
            if again.is_some_and(|again| again.get(key) == entries.get(key)) {
                entries.extend(alone.into_iter().flatten());
            }
        }
        entries.extend(self.unreadable.clone());
        serde_json::to_string_pretty(&entries).ok()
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
        if replace_file(&self.path, &serialized).is_ok() {
            self.saved = Some(serialized);
        }
    }
}

/// The entries of the file at `path`, none if there is no file.
fn read_entries(path: &Path) -> Result<Entries, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(contents) => serde_json::from_str(&contents)
            .map_err(|error| ConfigError::Parse(path.to_owned(), error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Entries::new()),
        Err(error) => Err(ConfigError::Io(path.to_owned(), error)),
    }
}

fn from_entries<T: DeserializeOwned>(entries: &Entries) -> Result<T, serde_json::Error> {
    serde_json::from_value(Value::Object(entries.clone()))
}

fn to_entries(value: &impl Serialize) -> Option<Entries> {
    match serde_json::to_value(value) {
        Ok(Value::Object(entries)) => Some(entries),
        _ => None,
    }
}

/// What `file` has and `known` has not, also inside the objects of both.
fn missing_from(file: &Entries, known: &Entries) -> Entries {
    let missing = file.iter().filter_map(|(key, value)| {
        let missing = match (value, known.get(key)) {
            (value, None) => value.clone(),
            (Value::Object(file), Some(Value::Object(known))) => {
                let missing = missing_from(file, known);
                (!missing.is_empty()).then_some(Value::Object(missing))?
            }
            _ => return None,
        };
        Some((key.clone(), missing))
    });
    missing.collect()
}

/// Puts what [`missing_from`] found back.
fn insert_missing(value: &mut Option<Value>, missing: &Value) {
    match (value, missing) {
        (Some(Value::Object(entries)), Value::Object(missing)) => {
            for (key, missing) in missing {
                let mut value = entries.remove(key);
                insert_missing(&mut value, missing);
                entries.extend(value.map(|value| (key.clone(), value)));
            }
        }
        (value @ None, missing) => *value = Some(missing.clone()),
        _ => {}
    }
}

/// Writes `contents` beside `path` and renames it over the file. Only the user
/// can read it: settings hold the access token of the MCP server.
fn replace_file(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = path.to_owned().into_os_string();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    create_private(&temporary)?.write_all(contents.as_bytes())?;
    std::fs::rename(&temporary, path)
}

fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let file = options.mode(0o600).open(path)?;
        // One that a crash left behind keeps the mode it has.
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }
    #[cfg(not(unix))]
    options.open(path)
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
        inner: Inner,
        shape: Shape,
        places: BTreeMap<String, u32>,
    }

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Inner {
        #[serde(alias = "old_level")]
        level: u32,
        deeper: BTreeMap<String, u32>,
    }

    #[derive(Serialize, Deserialize)]
    enum Shape {
        Round { size: u32 },
        Square { side: u32 },
    }

    impl Default for Shape {
        fn default() -> Self {
            Self::Round { size: 1 }
        }
    }

    #[derive(Default, Serialize, Deserialize, PartialEq, Debug)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        #[default]
        Plain,
        Fancy,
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

        let saved = saved(&file);

        assert_eq!(saved["mode"], "from_a_newer_build");
        assert_eq!(saved["count"], 4);
    }

    #[test]
    fn entries_without_a_field_are_saved_back_at_any_depth() {
        let mut file = file(
            r#"{
                "count": 3,
                "mode": "from_a_newer_build",
                "removed": { "list": [1, { "a": null }] },
                "inner": { "level": 5, "removed": { "x": 1 }, "deeper": { "a": 1 } }
            }"#,
        );
        assert_eq!(file.unreadable_keys().collect::<Vec<_>>(), ["mode"]);
        file.inner.level = 6;

        let saved = saved(&file);

        assert_eq!(
            saved["removed"],
            serde_json::json!({ "list": [1, { "a": null }] })
        );
        assert_eq!(
            saved["inner"],
            serde_json::json!({ "level": 6, "removed": { "x": 1 }, "deeper": { "a": 1 } })
        );
        assert_eq!(saved["mode"], "from_a_newer_build");
    }

    #[test]
    fn what_was_taken_out_of_a_map_does_not_come_back() {
        let mut file =
            file(r#"{ "places": { "a": 1, "b": 2 }, "inner": { "deeper": { "c": 3 } } }"#);
        file.places.remove("a");
        file.inner.deeper.clear();

        let saved = saved(&file);

        assert_eq!(saved["places"], serde_json::json!({ "b": 2 }));
        assert_eq!(saved["inner"]["deeper"], serde_json::json!({}));
    }

    /// Both names in one file, or both choices, could not be read again.
    #[test]
    fn an_unknown_entry_never_stops_its_neighbours_from_being_read() {
        let mut renamed = file(r#"{ "inner": { "old_level": 5 } }"#);
        assert_eq!(renamed.inner.level, 5);
        renamed.inner.level = 6;
        assert_eq!(
            saved(&renamed)["inner"],
            serde_json::json!({ "level": 6, "deeper": {} })
        );

        let mut changed = file(r#"{ "shape": { "Round": { "size": 2, "unknown": 1 } } }"#);
        assert_eq!(
            saved(&changed)["shape"],
            serde_json::json!({ "Round": { "size": 2, "unknown": 1 } })
        );
        changed.shape = Shape::Square { side: 3 };
        assert_eq!(
            saved(&changed)["shape"],
            serde_json::json!({ "Square": { "side": 3 } })
        );
    }

    #[test]
    fn valid_file_has_nothing_unreadable() {
        let file = file(r#"{ "mode": "fancy" }"#);

        assert_eq!(file.mode, Mode::Fancy);
        assert_eq!(file.unreadable_keys().count(), 0);
    }

    #[test]
    fn invalid_json_is_still_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.json");
        for contents in ["", "{ not json", r#"{ "name": "a", "cou"#, "[]"] {
            std::fs::write(&path, contents).unwrap();
            let error = SettingsFile::<Sample>::load(path.clone()).err().unwrap();
            assert!(matches!(error, ConfigError::Parse(..)));
            assert!(error.to_string().contains("broken.json"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_a_saved_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        // As a crash may have left it.
        std::fs::write(dir.path().join("desktop.json.tmp"), "half").unwrap();
        SettingsFile::new(path.clone(), DesktopSettings::default()).save();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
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

    fn file(contents: &str) -> SettingsFile<Sample> {
        let entries = serde_json::from_str(contents).unwrap();
        SettingsFile::from_entries(PathBuf::new(), entries).unwrap()
    }

    /// What saving `file` would write.
    fn saved(file: &SettingsFile<Sample>) -> Value {
        serde_json::from_str(&file.to_json().unwrap()).unwrap()
    }
}
