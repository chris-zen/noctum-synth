use std::path::PathBuf;

const CONFIG_FLAG: &str = "--config";

/// Command line of `synth-desktop-prophet-rev2`:
///
/// ```text
/// synth-desktop-prophet-rev2 [--config <dir>] [midi-port] [audio-output-device] [audio-input-device]
/// ```
///
/// `--config` may appear anywhere, as `--config <dir>` or `--config=<dir>`.
/// An empty positional argument counts as not given.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// Config root, holding `desktop.json` and the `prophet-rev2/` folder with
    /// `config.json`, the autosaved `patch.json`, `patches/` and `captures/`,
    /// instead of the platform's config folder.
    pub config_dir: Option<PathBuf>,
    pub midi_port: Option<String>,
    pub audio_output_device: Option<String>,
    pub audio_input_device: Option<String>,
}

impl Args {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut positional = Vec::new();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == CONFIG_FLAG {
                let value = args.next().ok_or_else(missing_config_value)?;
                parsed.config_dir = Some(config_dir(value)?);
            } else if let Some(value) = arg.strip_prefix("--config=") {
                parsed.config_dir = Some(config_dir(value.to_owned())?);
            } else if arg.starts_with("--") {
                return Err(format!("unknown option {arg}"));
            } else {
                positional.push(arg);
            }
        }

        let mut positional = positional
            .into_iter()
            .map(|arg| Some(arg).filter(|arg| !arg.is_empty()));
        parsed.midi_port = positional.next().flatten();
        parsed.audio_output_device = positional.next().flatten();
        parsed.audio_input_device = positional.next().flatten();
        Ok(parsed)
    }
}

fn config_dir(value: String) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err(missing_config_value());
    }
    Ok(PathBuf::from(value))
}

fn missing_config_value() -> String {
    format!("{CONFIG_FLAG} needs a folder path")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arguments_use_the_defaults() {
        assert_eq!(parse(&[]), Ok(Args::default()));
    }

    #[test]
    fn positional_arguments_keep_their_order() {
        let args = parse(&["port", "out", "in"]).unwrap();

        assert_eq!(args.midi_port.as_deref(), Some("port"));
        assert_eq!(args.audio_output_device.as_deref(), Some("out"));
        assert_eq!(args.audio_input_device.as_deref(), Some("in"));
        assert_eq!(args.config_dir, None);
    }

    #[test]
    fn empty_positional_argument_is_skipped_but_keeps_its_slot() {
        let args = parse(&["", "out"]).unwrap();

        assert_eq!(args.midi_port, None);
        assert_eq!(args.audio_output_device.as_deref(), Some("out"));
    }

    #[test]
    fn config_flag_takes_the_next_argument() {
        let args = parse(&["--config", "/tmp/synth-a"]).unwrap();

        assert_eq!(args.config_dir, Some(PathBuf::from("/tmp/synth-a")));
        assert_eq!(args.midi_port, None);
    }

    #[test]
    fn config_flag_accepts_equals_form() {
        let args = parse(&["--config=/tmp/synth-a"]).unwrap();

        assert_eq!(args.config_dir, Some(PathBuf::from("/tmp/synth-a")));
    }

    #[test]
    fn config_flag_can_sit_between_positional_arguments() {
        let args = parse(&["port", "--config", "/tmp/synth-a", "out"]).unwrap();

        assert_eq!(args.config_dir, Some(PathBuf::from("/tmp/synth-a")));
        assert_eq!(args.midi_port.as_deref(), Some("port"));
        assert_eq!(args.audio_output_device.as_deref(), Some("out"));
    }

    #[test]
    fn config_flag_without_a_folder_is_an_error() {
        assert!(parse(&["--config"]).is_err());
        assert!(parse(&["--config="]).is_err());
        assert!(parse(&["--config", ""]).is_err());
    }

    #[test]
    fn unknown_option_is_an_error() {
        assert_eq!(
            parse(&["--confg", "x"]),
            Err("unknown option --confg".to_owned())
        );
    }

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(|arg| (*arg).to_owned()))
    }
}
