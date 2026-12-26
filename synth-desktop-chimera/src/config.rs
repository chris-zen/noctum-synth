//! What the app keeps in `chimera/config.json`.

use serde::{Deserialize, Serialize};

use synth_chimera::PatchFile;
use synth_desktop_core::{
    analysis::real_time::RealTimeViewConfig,
    config::{ConfigError, SettingsFile, instrument_dir},
    midi::MidiInputEntry,
    viewport::WindowGeometry,
};

use crate::midi::CcMap;

/// Folder under the config root that holds everything of this app.
const INSTRUMENT: &str = "chimera";
const CONFIG_FILE: &str = "config.json";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChimeraConfig {
    /// The MIDI inputs chosen; `None` until the choice is first changed, which
    /// listens to every port there is.
    pub midi_inputs: Option<Vec<MidiInputEntry>>,
    pub cc_map: CcMap,
    /// The sound and volume as last left.
    pub patch: Option<PatchFile>,
    pub master_volume: Option<f32>,
    pub main_viewport: Option<WindowGeometry>,
    pub scope_open: bool,
    pub scope_viewport: Option<WindowGeometry>,
    pub scope: RealTimeViewConfig,
    /// Whether the computer keyboard plays notes.
    pub computer_keyboard: bool,
}

pub type Config = SettingsFile<ChimeraConfig>;

pub fn load() -> Result<Config, ConfigError> {
    let path = instrument_dir(INSTRUMENT)
        .ok_or(ConfigError::NoConfigDir)?
        .join(CONFIG_FILE);
    Config::load(path)
}
