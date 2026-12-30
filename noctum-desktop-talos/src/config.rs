//! What Talos keeps in `talos/config.json`.

use noctum_core::midi::nrpn::ParamSend;
use std::path::Path;

use serde::{Deserialize, Serialize};

use noctum_desktop_core::{
    config::{ConfigError, SettingsFile},
    library::ui::BrowserSettings,
};

use crate::midi::CcMap;

/// Folder under the config root that holds everything of Talos.
pub const INSTRUMENT: &str = "talos";

const CONFIG_FILE: &str = "config.json";

/// Everything of `config.json` that is Talos's.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TalosConfig {
    pub(crate) cc_map: CcMap,
    /// How a change in the app is sent over MIDI.
    pub(crate) param_send: ParamSend,
    /// Whether a pattern that a MIDI note selects starts at once, and not at the end of
    /// the loop.
    pub(crate) patterns_change_now: bool,
    /// Where the patch browser was left.
    pub(crate) browser: BrowserSettings,
}

pub type Config = SettingsFile<TalosConfig>;

/// Reads the settings from Talos's folder in the config root `root`, or starts from
/// defaults when there are none yet.
pub fn load(root: &Path) -> Result<Config, ConfigError> {
    Config::load(root.join(INSTRUMENT).join(CONFIG_FILE))
}
