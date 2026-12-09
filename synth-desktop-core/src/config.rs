//! Where the apps keep their settings and patches.

use std::{fmt, path::PathBuf, sync::OnceLock};

use directories::ProjectDirs;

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
