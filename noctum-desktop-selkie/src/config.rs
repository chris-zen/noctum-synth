//! What Selkie keeps in `selkie/config.json`.

use noctum_core::midi::nrpn::ParamSend;
use std::path::Path;

use serde::{Deserialize, Serialize};

use noctum_desktop_core::{
    config::{ConfigError, SettingsFile},
    library::ui::BrowserSettings,
};

use crate::midi::CcMap;

/// Folder under the config root that holds everything of Selkie.
pub const INSTRUMENT: &str = "selkie";

const CONFIG_FILE: &str = "config.json";

/// Everything of `config.json` that is Selkie's.
///
/// The builds in which Selkie was an app of its own had more here. Their patch
/// moved ([`crate::patch_store`]), and what they had of the app's settings gave way
/// to those in `desktop.json`. Their entries stay in the file, so that such a build
/// starts as it was left.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SelkieConfig {
    pub(crate) cc_map: CcMap,
    /// How a change in the app is sent over MIDI.
    pub(crate) param_send: ParamSend,
    /// Where the patch browser was left.
    pub(crate) browser: BrowserSettings,
}

pub type Config = SettingsFile<SelkieConfig>;

/// Reads the settings from Selkie's folder in the config root `root`, or starts from
/// defaults when there are none yet.
pub fn load(root: &Path) -> Result<Config, ConfigError> {
    Config::load(root.join(INSTRUMENT).join(CONFIG_FILE))
}
