//! What the app keeps in `chimera/config.json`.

use serde::{Deserialize, Serialize};

use synth_chimera::PatchFile;
use synth_core::midi::clock::MidiClockMode;
use synth_desktop_core::{
    analysis::real_time::RealTimeViewConfig,
    config::{ConfigError, SettingsFile, instrument_dir},
    library::ui::BrowserSettings,
    mcp::McpSettings,
    midi::MidiInputEntry,
    viewport::WindowGeometry,
};

use crate::{mcp, midi::CcMap};

/// Folder under the config root that holds everything of this app.
pub const INSTRUMENT: &str = "chimera";
const CONFIG_FILE: &str = "config.json";

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct ChimeraConfig {
    /// The MIDI inputs chosen; `None` until the choice is first changed, which
    /// listens to every port there is.
    pub midi_inputs: Option<Vec<MidiInputEntry>>,
    /// Whether the tempo comes from MIDI clock: off or slave, by `clock_source`.
    pub clock_mode: MidiClockMode,
    /// The input port whose clock is followed.
    pub clock_source: Option<String>,
    pub cc_map: CcMap,
    /// The sound and volume as last left.
    pub patch: Option<PatchFile>,
    pub master_volume: Option<f32>,
    /// The patch the sound last left came from.
    pub loaded_patch: Option<String>,
    pub browser: BrowserSettings,
    pub mcp: McpSettings,
    pub main_viewport: Option<WindowGeometry>,
    pub scope_open: bool,
    pub scope_viewport: Option<WindowGeometry>,
    pub scope: RealTimeViewConfig,
    /// Whether the computer keyboard plays notes.
    pub computer_keyboard: bool,
}

impl Default for ChimeraConfig {
    fn default() -> Self {
        Self {
            midi_inputs: None,
            clock_mode: MidiClockMode::Off,
            clock_source: None,
            cc_map: CcMap::default(),
            patch: None,
            master_volume: None,
            loaded_patch: None,
            browser: BrowserSettings::default(),
            mcp: mcp::default_settings(),
            main_viewport: None,
            scope_open: false,
            scope_viewport: None,
            scope: RealTimeViewConfig::default(),
            computer_keyboard: false,
        }
    }
}

pub type Config = SettingsFile<ChimeraConfig>;

pub fn load() -> Result<Config, ConfigError> {
    let path = instrument_dir(INSTRUMENT)
        .ok_or(ConfigError::NoConfigDir)?
        .join(CONFIG_FILE);
    Config::load(path)
}
