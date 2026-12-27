//! Where the app keeps its settings and the instruments' files.
//!
//! The config root holds `desktop.json`, the settings of the app
//! ([`DesktopSettings`]), and one folder per instrument for what is the
//! instrument's.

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

use crate::{
    audio::AudioConfig,
    host::WindowSettings,
    mcp::McpSettings,
    midi::{MidiInputEntry, Owners},
};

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
/// See [`SettingsFile::backup`].
const DESKTOP_BACKUP: &str = "desktop.backup.json";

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
    /// Gets everything that the file gets. A build that has no field for an entry
    /// and does not keep it takes it out of the file, but does not know this one.
    backup: Option<PathBuf>,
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
            backup: None,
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
                            // The error quotes what it could not read.
                            let why = if holds_secret(&key, &value) {
                                String::new()
                            } else {
                                format!(": {error}")
                            };
                            eprintln!(
                                "Config: ignoring unreadable \"{key}\", kept as is in the file{why}"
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
            backup: None,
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

    /// The entries that this build only keeps in the file: those it has no field
    /// for and those it could not read.
    pub fn unused(&self) -> Entries {
        let mut entries = self.unknown.clone();
        entries.extend(self.unreadable.clone());
        entries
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
        let mut files = std::iter::once(&self.path).chain(&self.backup);
        if files.all(|path| replace_file(path, &serialized).is_ok()) {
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

/// Whether the settings of the MCP server, which have its access token, are in
/// an entry.
fn holds_secret(key: &str, value: &Value) -> bool {
    key == "mcp"
        || value
            .as_object()
            .is_some_and(|entries| entries.iter().any(|(key, value)| holds_secret(key, value)))
}

fn add_missing(entries: &mut Entries, others: Entries) {
    for (key, value) in others {
        entries.entry(key).or_insert(value);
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

/// The settings of the app, the same whichever instrument is selected. They live
/// in `desktop.json` at the config root.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    /// The instrument that is selected, by [`crate::host::InstrumentInfo::folder`].
    /// It may be one that this build does not have.
    pub instrument: Option<String>,
    pub audio_device: Option<String>,
    /// Stereo pair played on each output device, by device name.
    pub audio_output_pairs: BTreeMap<String, u16>,
    pub audio_input: Option<String>,
    /// Stereo pair captured from each input device, by device name.
    pub audio_input_pairs: BTreeMap<String, u16>,
    pub sample_rate: Option<u32>,
    /// From 0 to 1, as it was last set: the app starts no louder.
    pub master_volume: f32,
    pub midi: MidiSettings,
    pub mcp: McpSettings,
    pub dark_theme: bool,
    /// Entries of their own in the file, so that one from another build does not
    /// take the others with it.
    #[serde(flatten)]
    pub window: WindowSettings,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            instrument: None,
            audio_device: None,
            audio_output_pairs: BTreeMap::new(),
            audio_input: None,
            audio_input_pairs: BTreeMap::new(),
            sample_rate: None,
            master_volume: 1.0,
            midi: MidiSettings::default(),
            mcp: McpSettings::default(),
            dark_theme: true,
            window: WindowSettings::default(),
        }
    }
}

impl DesktopSettings {
    /// Reads `desktop.json` in the config root `root`.
    ///
    /// Entries that the file does not have are filled in: from the backup, if an
    /// older build has taken them out, else from `older`, which are entries of the
    /// same form that were in an instrument's file before they became the app's.
    /// From the first save on they are in the file, and `older` counts no more.
    pub fn load(root: &Path, older: Entries) -> Result<SettingsFile<Self>, ConfigError> {
        let path = root.join(DESKTOP_FILE);
        let backup = root.join(DESKTOP_BACKUP);
        let mut entries = read_entries(&path)?;
        let all = to_entries(&Self::default()).unwrap_or_default();
        // A damaged backup is no matter while nothing is needed from it.
        if all.keys().any(|key| !entries.contains_key(key)) {
            add_missing(&mut entries, read_entries(&backup)?);
        }
        add_missing(&mut entries, older);

        let mut file = SettingsFile::<Self>::from_entries(path, entries)?;
        file.backup = Some(backup);
        file.midi.normalize();
        file.master_volume = file.master_volume.clamp(0.0, 1.0);
        Ok(file)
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

/// The MIDI ports of the app and what it does with them.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiSettings {
    pub inputs: Vec<MidiInputEntry>,
    pub clock_mode: MidiClockMode,
    pub clock_source: Option<String>,
    /// The output of each instrument, by its
    /// [`crate::host::InstrumentInfo::folder`].
    pub outputs: BTreeMap<String, MidiOutputSettings>,
}

impl MidiSettings {
    /// Listens to `port` too, if it does not yet.
    pub fn add_input(&mut self, port: String) {
        if !self.inputs.iter().any(|entry| entry.port == port) {
            self.inputs.push(MidiInputEntry::new(port));
            self.guess_own_inputs();
        }
    }

    /// Sends what `instrument` plays to `port`, or nowhere. If the device of the old
    /// one was its own input too, that is left to be guessed again.
    pub fn choose_output(&mut self, instrument: &str, port: Option<String>) {
        let output = self.output_mut(instrument);
        if let (Some(old), OwnInput::Port(own)) = (&output.port, &output.own_input)
            && old.eq_ignore_ascii_case(own)
        {
            output.own_input = OwnInput::NotChosen;
        }
        output.port = port;
        self.guess_own_inputs();
    }

    /// Where no own input was chosen, takes the input with the name of the output for
    /// it, as most synths have both on one device.
    ///
    /// Not one with Forward on. The user wants what comes in there on the output:
    /// it may be an interface with a keyboard at its input and the synth at its
    /// output, or a synth whose keys play it through the app.
    fn guess_own_inputs(&mut self) {
        for output in self.outputs.values_mut() {
            if output.own_input == OwnInput::NotChosen
                && let Some(port) = &output.port
                && let Some(input) = self
                    .inputs
                    .iter()
                    .find(|input| input.port.eq_ignore_ascii_case(port))
                && !input.forward
            {
                output.own_input = OwnInput::Port(input.port.clone());
            }
        }
    }

    /// Which instruments have the input `port` as their own, seen from the one that
    /// is `selected`.
    pub(crate) fn owners(&self, port: &str, selected: &str) -> Owners {
        let mut owners = Owners::default();
        for (instrument, output) in &self.outputs {
            if output.own_input.port() != Some(port) {
                continue;
            }
            if instrument == selected {
                owners.selected = true;
            } else {
                owners.others |= 1 << output.channel.min(15);
            }
        }
        if owners.selected {
            // Two on one channel cannot be told apart.
            owners.others &= !(1 << self.output(selected).channel.min(15));
        }
        owners
    }

    pub fn output(&self, instrument: &str) -> MidiOutputSettings {
        self.outputs.get(instrument).cloned().unwrap_or_default()
    }

    pub fn output_mut(&mut self, instrument: &str) -> &mut MidiOutputSettings {
        self.outputs.entry(instrument.to_owned()).or_default()
    }

    /// Drops choices that cannot hold: a clock source that is not one of the
    /// inputs, an output channel above 16, and clock modes the app does not offer.
    /// Guesses the own inputs that were not chosen yet.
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
        for output in self.outputs.values_mut() {
            if !output.clock_mode.is_supported() {
                output.clock_mode = MidiClockMode::Off;
            }
            output.channel = output.channel.min(15);
        }
        self.guess_own_inputs();
    }
}

/// The hardware that an instrument plays along with.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiOutputSettings {
    pub port: Option<String>,
    /// Zero-based MIDI channel of what is sent; 0 is channel 1.
    pub channel: u8,
    /// The clock mode that the hardware is set to.
    pub clock_mode: MidiClockMode,
    /// The input where what is played and turned on the hardware itself comes in.
    #[serde(skip_serializing_if = "OwnInput::is_not_chosen")]
    pub own_input: OwnInput,
}

/// The input that is a synth's own. Nothing that comes from it is sent back to the
/// synth, and nothing but its keys and wheels plays another one.
///
/// In the file it is a port, `null` for none, or not there while it was not chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Option<String>", into = "Option<String>")]
pub enum OwnInput {
    /// To be guessed as soon as there is an output.
    #[default]
    NotChosen,
    /// The user wants none.
    None,
    /// By the name it has in [`MidiSettings::inputs`].
    Port(String),
}

impl OwnInput {
    pub fn port(&self) -> Option<&str> {
        match self {
            Self::Port(port) => Some(port),
            Self::NotChosen | Self::None => None,
        }
    }

    fn is_not_chosen(&self) -> bool {
        *self == Self::NotChosen
    }
}

impl From<Option<String>> for OwnInput {
    fn from(port: Option<String>) -> Self {
        port.map_or(Self::None, Self::Port)
    }
}

impl From<OwnInput> for Option<String> {
    fn from(own_input: OwnInput) -> Self {
        match own_input {
            OwnInput::Port(port) => Some(port),
            OwnInput::NotChosen | OwnInput::None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::TempDir;

    use crate::{
        analysis::real_time::RealTimeViewConfig, host::Tab, mcp::generate_token, render::Monitor,
        viewport::WindowGeometry,
    };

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

        assert_eq!(saved["removed"], json!({ "list": [1, { "a": null }] }));
        assert_eq!(
            saved["inner"],
            json!({ "level": 6, "removed": { "x": 1 }, "deeper": { "a": 1 } })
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

        assert_eq!(saved["places"], json!({ "b": 2 }));
        assert_eq!(saved["inner"]["deeper"], json!({}));
    }

    /// Both names in one file, or both choices, could not be read again.
    #[test]
    fn an_unknown_entry_never_stops_its_neighbours_from_being_read() {
        let mut renamed = file(r#"{ "inner": { "old_level": 5 } }"#);
        assert_eq!(renamed.inner.level, 5);
        renamed.inner.level = 6;
        assert_eq!(
            saved(&renamed)["inner"],
            json!({ "level": 6, "deeper": {} })
        );

        let mut changed = file(r#"{ "shape": { "Round": { "size": 2, "unknown": 1 } } }"#);
        assert_eq!(
            saved(&changed)["shape"],
            json!({ "Round": { "size": 2, "unknown": 1 } })
        );
        changed.shape = Shape::Square { side: 3 };
        assert_eq!(saved(&changed)["shape"], json!({ "Square": { "side": 3 } }));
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
    fn what_a_later_build_knows_of_an_input_is_saved_back() {
        let root = tempfile::tempdir().unwrap();
        let input = json!({ "port": "Keys", "transpose": { "by": 12 } });
        let mut settings = load(root.path(), json!({ "midi": { "inputs": [input] } }));
        settings.midi.inputs[0].forward = true;
        settings.midi.add_input("Pads".into());
        settings.save();

        let saved = entries_of(&root, DESKTOP_FILE);
        let inputs = &saved["midi"]["inputs"];
        assert_eq!(inputs[0]["transpose"]["by"], 12);
        assert_eq!(inputs[0]["forward"], true);
        assert_eq!(inputs[1]["port"], "Pads");
    }

    #[test]
    fn an_entry_with_the_access_token_is_told_from_others() {
        assert!(holds_secret("mcp", &json!("a token in the wrong place")));
        assert!(holds_secret(
            "settings",
            &json!({ "mcp": { "port": "a token" } })
        ));
        assert!(!holds_secret("midi", &json!({ "inputs": 3 })));
    }

    #[test]
    fn every_entry_is_read_again() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = load(root.path(), json!({}));
        change_everything(&mut settings);
        settings.save();
        let saved = entries_of(&root, DESKTOP_FILE);
        let defaults = to_entries(&DesktopSettings::default()).unwrap();
        assert!(saved.keys().eq(defaults.keys()));
        for (key, value) in &saved {
            // Not in the message, as one of them holds a token.
            assert!(*value != defaults[key], "{key} was not changed");
        }

        // There is nothing left to take from elsewhere.
        load(
            root.path(),
            json!({ "tab": "Settings", "mcp": { "port": 1 } }),
        )
        .save();
        assert!(entries_of(&root, DESKTOP_FILE) == saved);
        assert!(entries_of(&root, DESKTOP_BACKUP) == saved);
    }

    #[test]
    fn entries_the_file_lacks_are_filled_in_once() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root,
            DESKTOP_FILE,
            r#"{ "sample_rate": 96000, "tab": "Sequencer" }"#,
        );
        let older = json!({
            "sample_rate": 44100,
            "tab": "Settings",
            "monitor": "both",
            "midi": { "inputs": [{ "port": "Keys" }], "clock_source": "Gone" },
        });

        let mut settings = load(root.path(), older.clone());
        assert_eq!(settings.sample_rate, Some(96_000));
        assert_eq!(settings.window.tab, Tab::Sequencer);
        assert_eq!(settings.window.monitor, Monitor::Both);
        assert_eq!(settings.midi.inputs[0].port, "Keys");
        assert_eq!(settings.midi.clock_source, None);

        settings.window.monitor = Monitor::Synth;
        settings.midi.inputs.clear();
        settings.save();
        let settings = load(root.path(), older);
        assert_eq!(settings.window.monitor, Monitor::Synth);
        assert!(settings.midi.inputs.is_empty());
    }

    /// Those builds know the file, but not all that is in it now.
    #[test]
    fn what_an_older_build_takes_out_of_the_file_comes_back() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = load(root.path(), json!({}));
        change_everything(&mut settings);
        settings.save();
        let saved = entries_of(&root, DESKTOP_FILE);

        write(
            &root,
            DESKTOP_FILE,
            r#"{ "audio_device": "Other", "sample_rate": null, "dark_theme": true }"#,
        );
        load(
            root.path(),
            json!({ "tab": "Sound", "mcp": { "port": 2000 } }),
        )
        .save();

        let mut expected = saved;
        expected["audio_device"] = "Other".into();
        expected["sample_rate"] = Value::Null;
        expected["dark_theme"] = true.into();
        assert!(entries_of(&root, DESKTOP_FILE) == expected);
    }

    #[test]
    fn an_entry_from_another_build_is_kept_and_takes_no_other_with_it() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root,
            DESKTOP_FILE,
            r#"{ "monitor": "headphones", "computer_keyboard": true, "new": { "x": 1 } }"#,
        );
        let mut settings = load(root.path(), json!({ "monitor": "both", "tab": "Mixer" }));
        assert_eq!(settings.window.monitor, Monitor::default());
        assert_eq!(settings.window.tab, Tab::default());
        assert!(settings.window.computer_keyboard);
        settings.save();

        let saved = entries_of(&root, DESKTOP_FILE);
        assert_eq!(saved["monitor"], "headphones");
        assert_eq!(saved["tab"], "Mixer");
        assert_eq!(saved["new"], json!({ "x": 1 }));
    }

    #[test]
    fn the_master_volume_is_never_out_of_range() {
        let root = tempfile::tempdir().unwrap();
        for (saved, loaded) in [(0.25, 0.25), (-1.0, 0.0), (7.0, 1.0)] {
            let settings = load(root.path(), json!({ "master_volume": saved }));
            assert_eq!(settings.master_volume, loaded);
        }
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        for broken in [DESKTOP_FILE, DESKTOP_BACKUP] {
            let root = tempfile::tempdir().unwrap();
            write(&root, broken, r#"{ "tab": "Sett"#);
            let error = DesktopSettings::load(root.path(), Entries::new());
            assert!(error.err().unwrap().to_string().contains(broken));
            let left = std::fs::read_to_string(root.path().join(broken)).unwrap();
            assert_eq!(left, r#"{ "tab": "Sett"#);
        }

        // Unless nothing is needed from it.
        let root = tempfile::tempdir().unwrap();
        load(root.path(), json!({})).save();
        write(&root, DESKTOP_BACKUP, "");
        load(root.path(), json!({})).save();
        assert!(!entries_of(&root, DESKTOP_BACKUP).is_empty());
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
    fn an_output_without_a_channel_sends_on_the_first() {
        let settings: MidiSettings =
            serde_json::from_str(r#"{ "outputs": { "a": { "port": "Synth" } } }"#).unwrap();

        assert_eq!(settings.output("a").port.as_deref(), Some("Synth"));
        assert_eq!(settings.output("a").channel, 0);
        assert_eq!(settings.output("b").port, None);
    }

    #[test]
    fn a_file_from_before_own_inputs_gets_the_device_of_its_output() {
        let root = tempfile::tempdir().unwrap();
        let load_with = |forward: bool| {
            let midi = json!({
                "inputs": [
                    { "port": "Synth Keys", "forward": true },
                    { "port": "Synth", "forward": forward },
                ],
                "outputs": { "a": { "port": "synth" }, "b": { "port": "Gone" }, "c": {} },
            });
            load(root.path(), json!({ "midi": midi })).midi.clone()
        };
        let midi = load_with(false);
        assert_eq!(midi.output("a").own_input.port(), Some("Synth"));
        assert_eq!(midi.output("b").own_input, OwnInput::NotChosen);
        assert_eq!(midi.output("c").own_input, OwnInput::NotChosen);

        // What was passed on goes on being passed on.
        let midi = load_with(true);
        assert_eq!(midi.output("a").own_input, OwnInput::NotChosen);
        assert_eq!(midi.owners("Synth", "a"), Owners::default());
    }

    #[test]
    fn an_own_input_of_none_stays() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = load(root.path(), json!({}));
        settings.midi.add_input("Synth".into());
        settings.midi.output_mut("a").own_input = OwnInput::None;
        settings.midi.choose_output("a", Some("Synth".into()));
        settings.save();
        let saved = &entries_of(&root, DESKTOP_FILE)["midi"]["outputs"]["a"];
        assert_eq!(saved["own_input"], Value::Null);
        assert!(saved.as_object().unwrap().contains_key("own_input"));
        let settings = load(root.path(), json!({}));
        assert_eq!(settings.midi.output("a").own_input, OwnInput::None);
    }

    #[test]
    fn the_own_input_goes_with_the_device_of_the_output() {
        let mut midi = MidiSettings::default();
        let own = |midi: &MidiSettings| midi.output("a").own_input;
        midi.choose_output("a", Some("One".into()));
        assert_eq!(own(&midi), OwnInput::NotChosen);
        for port in ["One", "Two"] {
            midi.add_input(port.into());
        }
        assert_eq!(own(&midi).port(), Some("One"));

        midi.choose_output("a", None);
        assert_eq!(own(&midi), OwnInput::NotChosen);
        midi.choose_output("a", Some("Two".into()));
        assert_eq!(own(&midi).port(), Some("Two"));

        // One of another device was chosen by the user.
        midi.output_mut("a").own_input = OwnInput::Port("One".into());
        midi.choose_output("a", Some("Three".into()));
        assert_eq!(own(&midi).port(), Some("One"));
    }

    #[test]
    fn an_input_belongs_to_those_who_have_it_as_their_own() {
        let mut midi = MidiSettings::default();
        for (instrument, port, channel) in [("a", "One", 0), ("b", "Two", 2), ("c", "One", 4)] {
            let output = midi.output_mut(instrument);
            output.own_input = OwnInput::Port(port.into());
            output.channel = channel;
        }
        let owners = |port, selected| {
            let Owners { selected, others } = midi.owners(port, selected);
            (selected, others)
        };
        assert_eq!(owners("Keys", "a"), (false, 0));
        assert_eq!(owners("One", "a"), (true, 1 << 4));
        assert_eq!(owners("One", "b"), (false, 1 << 0 | 1 << 4));
        assert_eq!(owners("Two", "b"), (true, 0));
        midi.output_mut("c").channel = 0;
        assert_eq!(midi.owners("One", "a").others, 0);
    }

    #[test]
    fn output_channel_roundtrips_and_is_clamped() {
        let mut settings = MidiSettings::default();
        settings.output_mut("a").channel = 9;
        let json = serde_json::to_string(&settings).unwrap();
        let restored: MidiSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.output("a").channel, 9);

        settings.output_mut("a").channel = 200;
        settings.normalize();
        assert_eq!(settings.output("a").channel, 15);
    }

    #[test]
    fn normalize_drops_modes_and_sources_that_cannot_hold() {
        let mut settings = MidiSettings {
            clock_mode: MidiClockMode::SlaveNoStartStop,
            clock_source: Some("Gone".into()),
            ..MidiSettings::default()
        };
        settings.output_mut("a").clock_mode = MidiClockMode::Master;

        settings.normalize();

        assert_eq!(settings.clock_mode, MidiClockMode::Slave);
        assert_eq!(settings.output("a").clock_mode, MidiClockMode::Off);
        assert_eq!(settings.clock_source, None);
    }

    fn load(root: &Path, older: Value) -> SettingsFile<DesktopSettings> {
        let Value::Object(older) = older else {
            panic!("no entries");
        };
        DesktopSettings::load(root, older).unwrap()
    }

    /// Gives every entry another value than it has at first.
    fn change_everything(settings: &mut DesktopSettings) {
        let place = WindowGeometry {
            x: 1.0,
            y: 2.0,
            w: 900.0,
            h: 700.0,
        };
        let mut real_time = RealTimeViewConfig::default();
        real_time.fft.fft_size = 1024;
        let mut midi = MidiSettings::default();
        midi.add_input("Keys".into());
        midi.output_mut("a").port = Some("Synth".into());
        *settings = DesktopSettings {
            instrument: Some("a".into()),
            audio_device: Some("Speakers".into()),
            audio_output_pairs: BTreeMap::from([("Speakers".into(), 1)]),
            audio_input: Some("Line In".into()),
            audio_input_pairs: BTreeMap::from([("Line In".into(), 2)]),
            sample_rate: Some(96_000),
            master_volume: 0.25,
            midi,
            mcp: McpSettings {
                auth_token: generate_token(),
                ..McpSettings::default()
            },
            dark_theme: false,
            window: WindowSettings {
                tab: Tab::Settings,
                main_viewport: Some(place),
                analysis_open: true,
                analysis_viewport: Some(place),
                analysis_view: Some("Views".into()),
                real_time,
                monitor: Monitor::Both,
                computer_keyboard: true,
            },
        };
    }

    fn write(root: &TempDir, name: &str, contents: &str) {
        std::fs::write(root.path().join(name), contents).unwrap();
    }

    fn entries_of(root: &TempDir, name: &str) -> Entries {
        read_entries(&root.path().join(name)).unwrap()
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
