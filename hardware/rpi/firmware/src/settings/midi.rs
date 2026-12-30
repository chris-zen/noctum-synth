//! The MIDI ports the board has, which one is listened to and on which channel.
//!
//! The MIDI thread reads these as it goes: a new port or channel takes effect
//! within a few milliseconds, without a restart.

use noctum_core::midi::nrpn::ParamSend;
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
    },
};

use noctum_core::midi::MidiChannel;
use noctum_hesper::instrument::MultiMode;

/// `Omni` in [`CHANNEL`]; the channels 1 to 16 are 1 to 16.
const OMNI: u8 = 0;

static CHANNEL: AtomicU8 = AtomicU8::new(OMNI);
static MULTI_MODE: AtomicBool = AtomicBool::new(false);
static PORT: Mutex<Option<String>> = Mutex::new(None);
static GENERATION: AtomicU32 = AtomicU32::new(0);

static REMOTE_ENABLED: AtomicBool = AtomicBool::new(true);
static REMOTE_CHANNEL: AtomicU8 = AtomicU8::new(OMNI);
static REMOTE_PORT: Mutex<Option<String>> = Mutex::new(None);
static REMOTE_GENERATION: AtomicU32 = AtomicU32::new(0);
/// The label of the port the synth's MIDI thread has open.
static OPEN_PORT: Mutex<Option<String>> = Mutex::new(None);

/// A raw MIDI device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub path: PathBuf,
    /// What the player sees and what the settings file keeps: the sound card's
    /// short id, which stays the same when the port is plugged in elsewhere.
    pub label: String,
}

/// The ports under `/dev/snd`, by card and device.
pub fn ports() -> Vec<Port> {
    ports_in(Path::new("/dev/snd"), Path::new("/proc/asound"))
}

fn ports_in(devices: &Path, cards: &Path) -> Vec<Port> {
    let Ok(entries) = std::fs::read_dir(devices) else {
        return Vec::new();
    };
    let mut found: Vec<(u32, u32, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (card, device) = name.strip_prefix("midiC")?.split_once('D')?;
            Some((card.parse().ok()?, device.parse().ok()?, entry.path()))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|(card, device, path)| {
            let id = std::fs::read_to_string(cards.join(format!("card{card}/id")))
                .map(|id| id.trim().to_string())
                .ok()
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| format!("card{card}"));
            let label = if device == 0 {
                id
            } else {
                format!("{id}:{device}")
            };
            Port { path, label }
        })
        .collect()
}

/// The port to listen to among `ports`: the one chosen, or the first.
pub fn pick<'a>(ports: &'a [Port], chosen: Option<&str>) -> Option<&'a Port> {
    chosen
        .and_then(|label| ports.iter().find(|port| port.label == label))
        .or_else(|| ports.first())
}

/// Listens to the port with this label, or to the first with `None`.
pub fn select_port(label: Option<String>) {
    *PORT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = label;
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn selected_port() -> Option<String> {
    PORT.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Changes whenever [`select_port`] is called.
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Relaxed)
}

/// How what the panel changes is sent, as an index into [`ParamSend::ALL`].
static PARAM_SEND: AtomicU8 = AtomicU8::new(1);

/// Sends what the panel changes this way.
pub fn select_param_send(send: ParamSend) {
    PARAM_SEND.store(send as u8, Ordering::Relaxed);
}

pub fn param_send() -> ParamSend {
    ParamSend::ALL[usize::from(PARAM_SEND.load(Ordering::Relaxed)) % ParamSend::ALL.len()]
}

/// Listens to this channel, from 0, or to all with `None`.
pub fn select_channel(channel: Option<u8>) {
    CHANNEL.store(
        channel.map_or(OMNI, |channel| channel.min(15) + 1),
        Ordering::Relaxed,
    );
}

pub fn selected_channel() -> Option<u8> {
    match CHANNEL.load(Ordering::Relaxed) {
        OMNI => None,
        channel => Some(channel - 1),
    }
}

/// Plays layer A from the selected channel, or channel 1 while that is all of
/// them, and layer B from the next.
pub fn select_multi_mode(enabled: bool) {
    MULTI_MODE.store(enabled, Ordering::Relaxed);
}

pub fn multi_mode() -> Option<MultiMode> {
    MULTI_MODE
        .load(Ordering::Relaxed)
        .then(|| MultiMode::new(MidiChannel::from_index(selected_channel().unwrap_or(0))))
}

/// Whether the front panel answers to Noctum Remote ([`crate::remote`]).
pub fn select_remote(enabled: bool) {
    REMOTE_ENABLED.store(enabled, Ordering::Relaxed);
    REMOTE_GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn remote_enabled() -> bool {
    REMOTE_ENABLED.load(Ordering::Relaxed)
}

/// Noctum Remote listens to this channel, from 0, or to all with `None`.
pub fn select_remote_channel(channel: Option<u8>) {
    REMOTE_CHANNEL.store(
        channel.map_or(OMNI, |channel| channel.min(15) + 1),
        Ordering::Relaxed,
    );
}

pub fn remote_channel() -> Option<u8> {
    match REMOTE_CHANNEL.load(Ordering::Relaxed) {
        OMNI => None,
        channel => Some(channel - 1),
    }
}

/// Listens for Noctum Remote on the port with this label, or on the one the
/// synth listens to with `None`.
pub fn select_remote_port(label: Option<String>) {
    *REMOTE_PORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = label;
    REMOTE_GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub fn remote_port() -> Option<String> {
    REMOTE_PORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Changes whenever the remote is turned on or off or given another port.
pub fn remote_generation() -> u32 {
    REMOTE_GENERATION.load(Ordering::Relaxed)
}

/// Says which port the synth's thread has open, or none.
pub fn set_open_port(label: Option<String>) {
    *OPEN_PORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = label;
    REMOTE_GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn open_port() -> Option<String> {
    OPEN_PORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Whether the synth's thread reads the remote's messages, because they come
/// by the same port: the remote has no port of its own, or has the one the
/// synth has open.
pub fn remote_with_synth() -> bool {
    match remote_port() {
        None => true,
        Some(label) => open_port().as_deref() == Some(label.as_str()),
    }
}

/// The port the remote's own thread should read: `None` while it is off or is
/// read by the synth's thread.
pub fn remote_own_port(ports: &[Port]) -> Option<Port> {
    if !remote_enabled() || remote_with_synth() {
        return None;
    }
    let label = remote_port()?;
    ports.iter().find(|port| port.label == label).cloned()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn port(label: &str) -> Port {
        Port {
            path: format!("/dev/snd/{label}").into(),
            label: label.into(),
        }
    }

    #[test]
    fn ports_are_found_in_card_order_and_named_by_the_cards_id() {
        let root = std::env::temp_dir().join(format!("noctum-midi-{}", std::process::id()));
        let (devices, cards) = (root.join("snd"), root.join("asound"));
        for name in [
            "midiC10D0",
            "midiC2D1",
            "midiC2D0",
            "pcmC0D0p",
            "seq",
            "midiCxD0",
        ] {
            fs::create_dir_all(&devices).unwrap();
            fs::write(devices.join(name), "").unwrap();
        }
        fs::create_dir_all(cards.join("card2")).unwrap();
        fs::write(cards.join("card2/id"), "Keystation49\n").unwrap();

        let labels: Vec<_> = ports_in(&devices, &cards)
            .into_iter()
            .map(|port| port.label)
            .collect();
        assert_eq!(labels, ["Keystation49", "Keystation49:1", "card10"]);
        assert!(ports_in(&root.join("nowhere"), &cards).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_chosen_port_wins_and_a_missing_one_falls_back_to_the_first() {
        let ports = [port("A"), port("B")];
        assert_eq!(pick(&ports, Some("B")), Some(&ports[1]));
        assert_eq!(pick(&ports, Some("gone")), Some(&ports[0]));
        assert_eq!(pick(&ports, None), Some(&ports[0]));
        assert_eq!(pick(&[], Some("B")), None);
    }

    #[test]
    fn choosing_a_port_or_a_channel_is_seen_by_the_reader() {
        let _turn = crate::settings::TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let before = generation();
        select_port(Some("UM-ONE".into()));
        assert_eq!(selected_port().as_deref(), Some("UM-ONE"));
        assert!(generation() != before);

        select_channel(Some(15));
        assert_eq!(selected_channel(), Some(15));
        select_channel(Some(40));
        assert_eq!(selected_channel(), Some(15));
        select_channel(Some(0));
        assert_eq!(selected_channel(), Some(0));
        select_channel(None);
        assert_eq!(selected_channel(), None);
        select_port(None);
    }

    #[test]
    fn the_remote_is_read_by_the_synths_thread_unless_it_has_another_port() {
        let _turn = crate::settings::TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let ports = [port("Keys"), port("Pads")];
        select_remote(true);
        set_open_port(Some("Keys".into()));
        select_remote_port(None);
        assert!(remote_with_synth());
        assert_eq!(remote_own_port(&ports), None);

        select_remote_port(Some("Pads".into()));
        assert!(!remote_with_synth());
        assert_eq!(remote_own_port(&ports), Some(ports[1].clone()));
        // Off, or a port that is not there, reads nothing.
        select_remote_port(Some("Gone".into()));
        assert_eq!(remote_own_port(&ports), None);
        select_remote_port(Some("Pads".into()));
        select_remote(false);
        assert_eq!(remote_own_port(&ports), None);
        select_remote(true);

        // The synth moved to the same port: its thread has it.
        set_open_port(Some("Pads".into()));
        assert!(remote_with_synth());
        assert_eq!(remote_own_port(&ports), None);

        select_remote_port(None);
        set_open_port(None);
    }

    #[test]
    fn the_remote_listens_to_every_channel_unless_told_otherwise() {
        let _turn = crate::settings::TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        assert_eq!(remote_channel(), None);
        select_remote_channel(Some(3));
        assert_eq!(remote_channel(), Some(3));
        select_remote_channel(Some(99));
        assert_eq!(remote_channel(), Some(15));
        select_remote_channel(None);
        assert_eq!(remote_channel(), None);
    }
}
