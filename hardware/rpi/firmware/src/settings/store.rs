//! The choices that last across starts, in a file of `key=value` lines.
//!
//! `/data/config/noctum-settings`, or the file `NOCTUM_SETTINGS` names. A file
//! that is missing or damaged is the same as no choices: the defaults and
//! `/etc/noctum-env` apply.

use noctum_core::midi::nrpn::ParamSend;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use noctum_core::dsp::FilterOversampling;
use noctum_hesper::instrument::MASTER_VOLUME_STEPS;

use crate::{instrument::InstrumentKind, output::AudioOutput, oversampling};

const DEFAULT_PATH: &str = "/data/config/noctum-settings";

/// What the player chose. `None` has not been chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    /// `None` is Hesper.
    pub instrument: Option<InstrumentKind>,
    /// The bank Selkie's patches view lists, 1 or 2; `None` lists both.
    pub selkie_bank: Option<u8>,
    pub audio_output: Option<AudioOutput>,
    /// The MIDI port as [`midi::Port::label`](super::midi::Port::label); `None`
    /// takes the first there is.
    pub midi_port: Option<String>,
    /// From 0; `None` listens to every channel.
    pub midi_channel: Option<u8>,
    /// Whether each layer plays from a channel of its own; `None` is off.
    pub multi_mode: Option<bool>,
    /// How what the panel changes is sent; `None` is as controllers.
    pub param_send: Option<ParamSend>,
    /// Whether Noctum Remote is on; `None` is on.
    pub remote: Option<bool>,
    /// The remote's port; `None` is the synth's.
    pub remote_port: Option<String>,
    /// The remote's channel, from 0; `None` listens to every channel.
    pub remote_channel: Option<u8>,
    /// Whether the patches view loads the program the cursor lands on; `None`
    /// is off.
    pub autoload: Option<bool>,
    /// The bank the patches view lists, 1 to 8; `None` lists every bank.
    pub bank: Option<u8>,
    /// `None` is off.
    pub filter_oversampling: Option<FilterOversampling>,
    /// The Master Volume step, 0 to 127; `None` is full.
    pub master_volume: Option<u8>,
    /// The number the unit answers to over MIDI; `None` is 0.
    pub device: Option<u8>,
    /// What a host calls the unit; `None` has not been named.
    pub name: Option<String>,
}

impl Stored {
    pub fn parse(text: &str) -> Self {
        let mut stored = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "instrument" => stored.instrument = InstrumentKind::parse(value),
                "selkie_bank" | "chimera_bank" => {
                    stored.selkie_bank = value.parse().ok().filter(|bank| (1..=2).contains(bank));
                }
                "audio_output" => stored.audio_output = AudioOutput::parse(value),
                "midi_port" if !value.is_empty() => stored.midi_port = Some(value.into()),
                "midi_channel" => {
                    stored.midi_channel = value.parse().ok().filter(|&channel| channel < 16);
                }
                "multi_mode" => {
                    stored.multi_mode = match value {
                        "on" => Some(true),
                        "off" => Some(false),
                        _ => None,
                    };
                }
                "param_send" => stored.param_send = ParamSend::parse(value),
                "remote" => {
                    stored.remote = match value {
                        "on" => Some(true),
                        "off" => Some(false),
                        _ => None,
                    };
                }
                "remote_port" if !value.is_empty() => stored.remote_port = Some(value.into()),
                "remote_channel" => {
                    stored.remote_channel = value.parse().ok().filter(|&channel| channel < 16);
                }
                "bank" => stored.bank = value.parse().ok().filter(|bank| (1..=8).contains(bank)),
                "autoload" => {
                    stored.autoload = match value {
                        "on" => Some(true),
                        "off" => Some(false),
                        _ => None,
                    };
                }
                "master_volume" => {
                    stored.master_volume = value
                        .parse()
                        .ok()
                        .filter(|&step| step <= MASTER_VOLUME_STEPS);
                }
                "filter_oversampling" => {
                    stored.filter_oversampling = oversampling::parse(value);
                }
                "device" => {
                    stored.device = value.parse().ok().filter(|&device| device < 127);
                }
                "name" if !value.is_empty() => stored.name = Some(value.into()),
                _ => {}
            }
        }
        stored
    }

    pub fn render(&self) -> String {
        let mut text = String::new();
        if let Some(kind) = self.instrument {
            text += &format!("instrument={}\n", kind.name());
        }
        if let Some(bank) = self.selkie_bank {
            text += &format!("selkie_bank={bank}\n");
        }
        if let Some(output) = self.audio_output {
            text += &format!("audio_output={}\n", output.name());
        }
        if let Some(port) = &self.midi_port {
            text += &format!("midi_port={port}\n");
        }
        if let Some(channel) = self.midi_channel {
            text += &format!("midi_channel={channel}\n");
        }
        if let Some(on) = self.multi_mode {
            text += if on {
                "multi_mode=on\n"
            } else {
                "multi_mode=off\n"
            };
        }
        if let Some(send) = self.param_send {
            text += &format!("param_send={}\n", send.name());
        }
        if let Some(on) = self.remote {
            text += if on { "remote=on\n" } else { "remote=off\n" };
        }
        if let Some(port) = &self.remote_port {
            text += &format!("remote_port={port}\n");
        }
        if let Some(channel) = self.remote_channel {
            text += &format!("remote_channel={channel}\n");
        }
        if let Some(bank) = self.bank {
            text += &format!("bank={bank}\n");
        }
        if let Some(on) = self.autoload {
            text += if on {
                "autoload=on\n"
            } else {
                "autoload=off\n"
            };
        }
        if let Some(value) = self.filter_oversampling {
            text += &format!("filter_oversampling={}\n", oversampling::name(value));
        }
        if let Some(step) = self.master_volume {
            text += &format!("master_volume={step}\n");
        }
        if let Some(device) = self.device {
            text += &format!("device={device}\n");
        }
        if let Some(name) = &self.name {
            text += &format!("name={name}\n");
        }
        text
    }
}

/// Where the choices are kept.
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn from_env() -> Self {
        Self::at(
            std::env::var_os("NOCTUM_SETTINGS").map_or_else(|| DEFAULT_PATH.into(), PathBuf::from),
        )
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Stored {
        fs::read_to_string(&self.path)
            .map_or_else(|_| Stored::default(), |text| Stored::parse(&text))
    }

    /// Writes the choices whole, so that a power cut leaves the old file or the
    /// new one.
    pub fn save(&self, stored: &Stored) -> io::Result<()> {
        let directory = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, stored.render())?;
        fs::rename(&temporary, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_a_round_trip() {
        let stored = Stored {
            instrument: Some(InstrumentKind::Selkie),
            selkie_bank: Some(2),
            audio_output: Some(AudioOutput::Usb),
            midi_port: Some("Keystation49".into()),
            midi_channel: Some(9),
            multi_mode: Some(true),
            param_send: Some(ParamSend::Nrpn),
            remote: Some(false),
            remote_port: Some("SL MkIII".into()),
            remote_channel: Some(15),
            autoload: Some(true),
            bank: Some(6),
            filter_oversampling: Some(FilterOversampling::X2),
            master_volume: Some(64),
            device: Some(3),
            name: Some("Left one".into()),
        };
        assert_eq!(Stored::parse(&stored.render()), stored);
    }

    #[test]
    fn nothing_chosen_is_an_empty_file() {
        assert_eq!(Stored::default().render(), "");
        assert_eq!(Stored::parse(""), Stored::default());
    }

    #[test]
    fn damaged_lines_are_ignored_one_by_one() {
        let stored = Stored::parse(
            "garbage\naudio_output=toaster\nmidi_channel=16\nmidi_port=\nmidi_channel=x\n\
			 midi_port = UM-ONE \nunknown=1\nmaster_volume=128\n",
        );
        assert_eq!(
            stored,
            Stored {
                audio_output: None,
                midi_port: Some("UM-ONE".into()),
                ..Stored::default()
            }
        );
    }

    #[test]
    fn the_instrument_is_the_rev2_unless_a_readable_choice_says_otherwise() {
        assert_eq!(Stored::parse("").instrument, None);
        assert_eq!(Stored::parse("instrument=organ").instrument, None);
        assert_eq!(Stored::parse("\u{fffd}\u{0}garbage").instrument, None);
        assert_eq!(
            Stored::parse("instrument=selkie").instrument,
            Some(InstrumentKind::Selkie)
        );
        // A file written before there was a choice is read as it was.
        let old = Stored::parse("midi_channel=3\nbank=8\n");
        assert_eq!(
            (old.instrument, old.midi_channel, old.bank),
            (None, Some(3), Some(8))
        );
        assert_eq!(old.render(), "midi_channel=3\nbank=8\n");
    }

    #[test]
    fn the_remotes_choices_are_read_and_damaged_ones_ignored() {
        let stored = Stored::parse("remote=off\nremote_channel=16\nremote_port=\n");
        assert_eq!(stored.remote, Some(false));
        assert_eq!((stored.remote_channel, stored.remote_port), (None, None));
        assert_eq!(Stored::parse("remote=maybe").remote, None);
        assert_eq!(Stored::parse("remote=on").remote, Some(true));
    }

    #[test]
    fn saving_replaces_the_file_and_loading_reads_it_back() {
        let directory = std::env::temp_dir().join(format!("noctum-store-{}", std::process::id()));
        let store = Store::at(directory.join("config").join("settings"));
        assert_eq!(store.load(), Stored::default());
        let first = Stored {
            midi_channel: Some(0),
            ..Stored::default()
        };
        store.save(&first).unwrap();
        assert_eq!(store.load(), first);
        let second = Stored {
            audio_output: Some(AudioOutput::Onboard),
            ..first
        };
        store.save(&second).unwrap();
        assert_eq!(store.load(), second);
        assert!(!directory.join("config").join("settings.tmp").exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
