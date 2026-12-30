//! The Noctum Mini's settings at work: it tells the panel what the pages hold
//! and does what the player changes there.

use noctum_core::midi::nrpn::ParamSend;
use std::{
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use noctum_core::dsp::FilterOversampling;
use noctum_hesper::instrument::{MASTER_VOLUME_STEPS, master_volume_step};
use noctum_hesper_panel::ui::settings::SettingChange;
use noctum_protocol::link::device::Setting;

use crate::{
    instrument::{self, InstrumentKind},
    output::{AudioOutput, audio_output, set_audio_output},
    oversampling,
    panel::any::AnyPanel,
    settings::{
        host,
        midi::{self, Port},
        network::{self, Address, Code, Credentials},
        pages::{
            ADDRESS, AUDIO, AUTOLOAD, CHANNEL, DISCONNECT, FILTER_OVERSAMPLING, INSTRUMENT, MIDI,
            MULTI_MODE, NETWORK, OUTPUT, OUTPUTS, PARAM_SEND, PATCHES, PORT, REBOOT, REMOTE,
            REMOTE_CHANNEL, REMOTE_ENABLED, REMOTE_PORT, SETUP_CODE, SWITCH, SYNTH, SYSTEM,
        },
        store::{Store, Stored},
    },
};

/// How often what the pages show is looked at again.
const REFRESH: Duration = Duration::from_secs(1);
/// How long the Master Volume has to rest before it is kept, so that a sweep of
/// a controller does not write the card at every step.
const VOLUME_SETTLE: Duration = Duration::from_secs(1);

/// What the system page can ask of the board: only a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Reboot,
}

/// What the settings look at and act on in the world; the tests replace them.
#[derive(Clone, Copy)]
pub struct Sources {
    pub ports: fn() -> Vec<Port>,
    pub addresses: fn() -> Vec<Address>,
    /// How a phone joins the setup hotspot, if this image has one.
    pub setup: fn() -> Option<Credentials>,
    pub power: fn(Power),
    /// Leaves the Wi-Fi network and brings the setup hotspot back.
    pub disconnect: fn(),
}

impl Sources {
    /// The board itself.
    pub fn board() -> Self {
        Self {
            ports: midi::ports,
            addresses: network::addresses,
            setup: network::setup_credentials,
            power,
            disconnect: network::disconnect,
        }
    }
}

/// The settings of this board, kept in a [`Store`].
pub struct Mini {
    store: Store,
    stored: Stored,
    /// The output of an image that has only one, which cannot be changed.
    fixed_output: Option<AudioOutput>,
    /// `NOCTUM_FILTER_OVERSAMPLING`, which the page cannot change.
    oversampling_override: Option<FilterOversampling>,
    sources: Sources,
    /// The ports the pages list, behind "Auto".
    ports: Vec<Port>,
    shown: Shown,
    /// The hotspot's login, once the program that makes it has answered.
    setup_reply: Arc<Mutex<Option<Option<Setup>>>>,
    setup: Option<Setup>,
    next_refresh: Instant,
    /// A Master Volume step not yet kept, and since when it has held.
    unkept_volume: Option<(u8, Instant)>,
}

/// What the panel was last told, so that only changes are sent: telling it again
/// would move the player's cursor back.
#[derive(Default)]
struct Shown {
    instrument: Option<InstrumentKind>,
    ports: Option<Vec<String>>,
    port: Option<Option<String>>,
    audio: Option<AudioOutput>,
    channel: Option<Option<u8>>,
    multi_mode: Option<bool>,
    param_send: Option<ParamSend>,
    remote: Option<bool>,
    /// The ports the remote's page lists.
    remote_ports: Option<Vec<String>>,
    remote_port: Option<Option<String>>,
    remote_channel: Option<Option<u8>>,
    oversampling: Option<FilterOversampling>,
    /// The network page: its words, whether it has the code and whether it has
    /// the button that leaves the network.
    network: Option<(String, bool, bool)>,
    autoload: Option<bool>,
    /// Whether the bank that was kept has been given to the panel.
    bank: bool,
}

/// How a phone joins the setup hotspot, and the QR code that does it.
struct Setup {
    credentials: Credentials,
    code: Code,
}

impl Mini {
    /// Reads the stored choices and puts the MIDI and oversampling ones into effect. The audio
    /// output is [`Mini::stored_output`]'s to apply, since the caller weighs it
    /// against the environment.
    pub fn new(store: Store, fixed_output: Option<AudioOutput>) -> Self {
        let mut mini = Self::with(store, fixed_output, Sources::board());
        mini.oversampling_override = oversampling::from_env();
        if let Some(value) = mini.oversampling_override {
            oversampling::select(value);
        }
        mini
    }

    pub fn with(store: Store, fixed_output: Option<AudioOutput>, sources: Sources) -> Self {
        let stored = store.load();
        instrument::select(stored.instrument.unwrap_or_default());
        oversampling::select(
            stored
                .filter_oversampling
                .unwrap_or(FilterOversampling::Off),
        );
        midi::select_port(stored.midi_port.clone());
        midi::select_channel(stored.midi_channel);
        midi::select_multi_mode(stored.multi_mode.unwrap_or(false));
        midi::select_param_send(stored.param_send.unwrap_or_default());
        midi::select_remote(stored.remote.unwrap_or(true));
        midi::select_remote_port(stored.remote_port.clone());
        midi::select_remote_channel(stored.remote_channel);
        host::select_device(stored.device.unwrap_or(0));
        host::select_name(stored.name.as_deref().unwrap_or_default());
        let setup_reply = Arc::new(Mutex::new(None));
        let reply = Arc::clone(&setup_reply);
        let ask = sources.setup;
        // The program takes a moment; the screen does not wait for it.
        let _ = thread::Builder::new()
            .name("noctum-setup-code".into())
            .spawn(move || {
                let setup = ask().and_then(|credentials| {
                    let code = Code::encode(&credentials.payload)?;
                    Some(Setup { credentials, code })
                });
                *reply
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(setup);
            });
        Self {
            store,
            stored,
            fixed_output,
            oversampling_override: None,
            sources,
            ports: Vec::new(),
            shown: Shown::default(),
            setup_reply,
            setup: None,
            next_refresh: Instant::now(),
            unkept_volume: None,
        }
    }

    /// The screen has a new panel: it is told everything again.
    pub fn panel_changed(&mut self) {
        self.shown = Shown::default();
        self.next_refresh = Instant::now();
    }

    /// The output the player chose last time.
    pub fn stored_output(&self) -> Option<AudioOutput> {
        self.stored.audio_output
    }

    /// The Master Volume step the player left.
    pub fn stored_volume(&self) -> Option<u8> {
        self.stored.master_volume
    }

    /// Keeps the Master Volume `gain` once it has rested a moment. Called often.
    pub fn keep_volume(&mut self, gain: f32, now: Instant) {
        let step = master_volume_step(gain);
        if step == self.stored.master_volume.unwrap_or(MASTER_VOLUME_STEPS) {
            self.unkept_volume = None;
            return;
        }
        match self.unkept_volume {
            Some((held, since)) if held == step => {
                if now.duration_since(since) >= VOLUME_SETTLE {
                    self.save_volume();
                }
            }
            _ => self.unkept_volume = Some((step, now)),
        }
    }

    fn save_volume(&mut self) {
        if let Some((step, _)) = self.unkept_volume.take() {
            self.stored.master_volume = Some(step);
            self.save();
        }
    }

    /// Makes a change that a host asked for over MIDI.
    pub fn apply(&mut self, setting: Setting) -> bool {
        let change = |page, item, value| SettingChange { page, item, value };
        match setting {
            Setting::Device(device) => {
                host::select_device(device);
                self.stored.device = Some(device);
                self.save()
            }
            Setting::Name(name) => {
                // The file keeps a line a choice.
                let name: String = name.chars().filter(|c| !c.is_control()).collect();
                let name = name.trim();
                host::select_name(name);
                self.stored.name = (!name.is_empty()).then(|| name.into());
                self.save()
            }
            Setting::Channel(channel) => self.change(change(MIDI, CHANNEL, channel)),
            Setting::MultiMode(on) => self.change(change(MIDI, MULTI_MODE, on.into())),
            Setting::Output(output) => self.change(change(AUDIO, OUTPUT, output)),
            Setting::Oversampling(choice) => {
                self.change(change(AUDIO, FILTER_OVERSAMPLING, choice))
            }
        }
    }

    /// Looks at what the pages show, now and then, and tells the panel what
    /// changed.
    pub fn refresh(&mut self, panel: &mut AnyPanel) {
        let now = Instant::now();
        if now < self.next_refresh {
            return;
        }
        self.next_refresh = now + REFRESH;
        self.show_instrument(panel);
        self.show_ports(panel);
        self.show_audio(panel);
        self.show_oversampling(panel);
        self.show_channel(panel);
        self.show_multi_mode(panel);
        self.show_param_send(panel);
        self.show_remote(panel);
        self.show_autoload(panel);
        self.keep_bank(panel);
        self.show_network(panel);
    }

    /// Does what a page asks for. `false` says it could not.
    pub fn change(&mut self, change: SettingChange) -> bool {
        let value = usize::from(change.value);
        // Selkie's page has one of its own where Hesper's has Multi Mode.
        if (change.page, change.item) == (MIDI, PARAM_SEND)
            && instrument::selected() == InstrumentKind::Selkie
        {
            return self.choose_param_send(value);
        }
        // Hesper's own are not on Selkie's pages.
        let hesper_only = matches!(
            (change.page, change.item),
            (AUDIO, FILTER_OVERSAMPLING) | (MIDI, MULTI_MODE)
        );
        if hesper_only && instrument::selected() != InstrumentKind::Hesper {
            return false;
        }
        match (change.page, change.item) {
            (SYNTH, INSTRUMENT) => self.choose_instrument(value),
            (AUDIO, OUTPUT) => self.choose_output(value),
            (AUDIO, FILTER_OVERSAMPLING) => self.choose_oversampling(value),
            (MIDI, PORT) => self.choose_port(value),
            (MIDI, CHANNEL) => self.choose_channel(value),
            (MIDI, MULTI_MODE) => self.choose_multi_mode(value),
            (PATCHES, AUTOLOAD) => self.choose_autoload(value),
            (REMOTE, REMOTE_ENABLED) => self.choose_remote(value),
            (REMOTE, REMOTE_PORT) => self.choose_remote_port(value),
            (REMOTE, REMOTE_CHANNEL) => self.choose_remote_channel(value),
            (SYSTEM, REBOOT) => self.power_off(Power::Reboot),
            (NETWORK, DISCONNECT) => self.leave_wifi(),
            _ => false,
        }
    }

    fn choose_instrument(&mut self, value: usize) -> bool {
        let Some(kind) = InstrumentKind::ALL.get(value).copied() else {
            return false;
        };
        instrument::select(kind);
        eprintln!("noctum: instrument {}", kind.name());
        self.stored.instrument = Some(kind);
        self.save()
    }

    fn choose_output(&mut self, value: usize) -> bool {
        let Some(output) = [AudioOutput::Onboard, AudioOutput::Usb].get(value).copied() else {
            return false;
        };
        if self.fixed_output.is_some() {
            eprintln!("noctum: this image has one audio output; it cannot be changed");
            return false;
        }
        set_audio_output(output);
        self.stored.audio_output = Some(output);
        self.save()
    }

    fn choose_oversampling(&mut self, value: usize) -> bool {
        let Some(chosen) = oversampling::CHOICES.get(value).copied() else {
            return false;
        };
        if self.oversampling_override.is_some() {
            eprintln!("noctum: NOCTUM_FILTER_OVERSAMPLING is set; the page cannot change it");
            // The page is told again what plays.
            self.shown.oversampling = None;
            return false;
        }
        oversampling::select(chosen);
        self.stored.filter_oversampling = Some(chosen);
        self.save()
    }

    fn choose_port(&mut self, value: usize) -> bool {
        let label = match value.checked_sub(1) {
            None => None,
            Some(index) => match self.ports.get(index) {
                Some(port) => Some(port.label.clone()),
                None => return false,
            },
        };
        midi::select_port(label.clone());
        self.stored.midi_port = label;
        self.save()
    }

    fn choose_channel(&mut self, value: usize) -> bool {
        let channel = match value {
            0 => None,
            1..=16 => Some((value - 1) as u8),
            _ => return false,
        };
        midi::select_channel(channel);
        self.stored.midi_channel = channel;
        self.save()
    }

    fn choose_param_send(&mut self, value: usize) -> bool {
        let Some(send) = ParamSend::ALL.get(value).copied() else {
            return false;
        };
        midi::select_param_send(send);
        self.stored.param_send = Some(send);
        self.save()
    }

    fn choose_multi_mode(&mut self, value: usize) -> bool {
        if value >= SWITCH.len() {
            return false;
        }
        let on = value == 1;
        midi::select_multi_mode(on);
        self.stored.multi_mode = Some(on);
        self.save()
    }

    /// "On" is the last option of the switch: turning right enables.
    fn choose_autoload(&mut self, value: usize) -> bool {
        if value >= SWITCH.len() {
            return false;
        }
        self.stored.autoload = Some(value == 1);
        self.save()
    }

    fn choose_remote(&mut self, value: usize) -> bool {
        if value >= SWITCH.len() {
            return false;
        }
        let on = value == 1;
        midi::select_remote(on);
        self.stored.remote = Some(on);
        self.save()
    }

    fn choose_remote_port(&mut self, value: usize) -> bool {
        let label = match value.checked_sub(1) {
            None => None,
            Some(index) => match self.ports.get(index) {
                Some(port) => Some(port.label.clone()),
                None => return false,
            },
        };
        midi::select_remote_port(label.clone());
        self.stored.remote_port = label;
        self.save()
    }

    fn choose_remote_channel(&mut self, value: usize) -> bool {
        let channel = match value {
            0 => None,
            1..=16 => Some((value - 1) as u8),
            _ => return false,
        };
        midi::select_remote_channel(channel);
        self.stored.remote_channel = channel;
        self.save()
    }

    fn leave_wifi(&mut self) -> bool {
        (self.sources.disconnect)();
        true
    }

    fn power_off(&mut self, action: Power) -> bool {
        // A level that has not rested yet is not lost.
        self.save_volume();
        (self.sources.power)(action);
        true
    }

    /// A choice that cannot be kept still takes effect; the player is told in
    /// the log.
    fn save(&self) -> bool {
        if let Err(error) = self.store.save(&self.stored) {
            eprintln!("noctum: could not save the settings: {error}");
        }
        true
    }

    fn show_instrument(&mut self, panel: &mut AnyPanel) {
        let kind = instrument::selected();
        if self.shown.instrument != Some(kind) {
            panel.set_active(usize::from(SYNTH), usize::from(INSTRUMENT), kind.index());
            self.shown.instrument = Some(kind);
        }
    }

    fn show_ports(&mut self, panel: &mut AnyPanel) {
        self.ports = (self.sources.ports)();
        let labels: Vec<String> = self.ports.iter().map(|port| port.label.clone()).collect();
        let chosen = self.stored.midi_port.clone();
        let changed = self.shown.ports.as_ref() != Some(&labels);
        if changed {
            let mut names = vec!["Auto"];
            names.extend(labels.iter().map(String::as_str));
            panel.set_choices(usize::from(MIDI), usize::from(PORT), &names);
        }
        if changed || self.shown.port.as_ref() != Some(&chosen) {
            let index = chosen
                .as_ref()
                .and_then(|label| labels.iter().position(|port| port == label))
                .map_or(0, |position| position + 1);
            panel.set_active(usize::from(MIDI), usize::from(PORT), index);
        }
        self.shown.ports = Some(labels);
        self.shown.port = Some(chosen);
    }

    /// The remote page: the switch, the input beside the MIDI page's ports, and
    /// the channel.
    fn show_remote(&mut self, panel: &mut AnyPanel) {
        let labels: Vec<String> = self.ports.iter().map(|port| port.label.clone()).collect();
        let chosen = self.stored.remote_port.clone();
        if self.shown.remote_ports.as_ref() != Some(&labels) {
            let mut names = vec!["Auto"];
            names.extend(labels.iter().map(String::as_str));
            panel.set_choices(usize::from(REMOTE), usize::from(REMOTE_PORT), &names);
            self.shown.remote_port = None;
            self.shown.remote_ports = Some(labels.clone());
        }
        if self.shown.remote_port.as_ref() != Some(&chosen) {
            let index = chosen
                .as_ref()
                .and_then(|label| labels.iter().position(|port| port == label))
                .map_or(0, |position| position + 1);
            panel.set_active(usize::from(REMOTE), usize::from(REMOTE_PORT), index);
            self.shown.remote_port = Some(chosen);
        }
        let on = self.stored.remote.unwrap_or(true);
        if self.shown.remote != Some(on) {
            panel.set_active(
                usize::from(REMOTE),
                usize::from(REMOTE_ENABLED),
                usize::from(on),
            );
            self.shown.remote = Some(on);
        }
        let channel = self.stored.remote_channel;
        if self.shown.remote_channel != Some(channel) {
            let index = channel.map_or(0, |channel| usize::from(channel) + 1);
            panel.set_active(usize::from(REMOTE), usize::from(REMOTE_CHANNEL), index);
            self.shown.remote_channel = Some(channel);
        }
    }

    /// The first time, lists the bank that was kept; after that, keeps the bank
    /// the player turned to. Each instrument has its own.
    fn keep_bank(&mut self, panel: &mut AnyPanel) {
        let stored = match panel.kind() {
            InstrumentKind::Hesper => &mut self.stored.bank,
            InstrumentKind::Selkie => &mut self.stored.selkie_bank,
        };
        if !self.shown.bank {
            panel.set_bank_filter(stored.unwrap_or(0));
            self.shown.bank = true;
            return;
        }
        let bank = panel.bank_filter();
        if bank != stored.unwrap_or(0) {
            *stored = (bank > 0).then_some(bank);
            self.save();
        }
    }

    fn show_autoload(&mut self, panel: &mut AnyPanel) {
        let on = self.stored.autoload.unwrap_or(false);
        if self.shown.autoload != Some(on) {
            panel.set_active(usize::from(PATCHES), usize::from(AUTOLOAD), usize::from(on));
            panel.set_autoload(on);
            self.shown.autoload = Some(on);
        }
    }

    fn show_audio(&mut self, panel: &mut AnyPanel) {
        let output = audio_output();
        if self.shown.audio != Some(output) {
            let index = OUTPUTS
                .iter()
                .position(|name| {
                    *name
                        == if output == AudioOutput::Usb {
                            "USB"
                        } else {
                            "Onboard"
                        }
                })
                .unwrap_or(0);
            panel.set_active(usize::from(AUDIO), usize::from(OUTPUT), index);
            self.shown.audio = Some(output);
        }
    }

    fn show_oversampling(&mut self, panel: &mut AnyPanel) {
        let value = oversampling::selected();
        if self.shown.oversampling != Some(value) {
            panel.set_active(
                usize::from(AUDIO),
                usize::from(FILTER_OVERSAMPLING),
                oversampling::index(value),
            );
            self.shown.oversampling = Some(value);
        }
    }

    fn show_channel(&mut self, panel: &mut AnyPanel) {
        let channel = self.stored.midi_channel;
        if self.shown.channel != Some(channel) {
            let index = channel.map_or(0, |channel| usize::from(channel) + 1);
            panel.set_active(usize::from(MIDI), usize::from(CHANNEL), index);
            // The parameters' MIDI Ch. shows and chooses the same one.
            panel.set_midi_channel(index);
            self.shown.channel = Some(channel);
        }
    }

    fn show_param_send(&mut self, panel: &mut AnyPanel) {
        let send = self.stored.param_send.unwrap_or_default();
        if instrument::selected() == InstrumentKind::Selkie && self.shown.param_send != Some(send) {
            panel.set_active(usize::from(MIDI), usize::from(PARAM_SEND), send as usize);
            self.shown.param_send = Some(send);
        }
    }

    fn show_multi_mode(&mut self, panel: &mut AnyPanel) {
        if instrument::selected() != InstrumentKind::Hesper {
            return;
        }
        let on = self.stored.multi_mode.unwrap_or(false);
        if self.shown.multi_mode != Some(on) {
            panel.set_active(usize::from(MIDI), usize::from(MULTI_MODE), usize::from(on));
            self.shown.multi_mode = Some(on);
        }
    }

    /// The network page: how to join the setup hotspot while it is up, and the
    /// addresses of the board otherwise.
    fn show_network(&mut self, panel: &mut AnyPanel) {
        if self.setup.is_none()
            && let Some(Some(setup)) = self
                .setup_reply
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
        {
            self.setup = Some(setup);
        }
        let addresses = (self.sources.addresses)();
        let hotspot = self
            .setup
            .as_ref()
            .filter(|_| network::hotspot_is_up(&addresses));
        // This image can leave a network only if it has the setup service, which
        // is also what has the setup password.
        let password = self
            .setup
            .as_ref()
            .map(|setup| setup.credentials.password.as_str());
        let text = match hotspot {
            Some(setup) => setup.credentials.instructions(),
            None => network::describe(&addresses, password),
        };
        let leavable = password.is_some() && network::wifi_is_joined(&addresses);
        let shown = (text, hotspot.is_some(), leavable);
        if self.shown.network.as_ref() == Some(&shown) {
            return;
        }
        let page = usize::from(NETWORK);
        panel.set_text(page, usize::from(ADDRESS), &shown.0);
        match hotspot {
            Some(setup) => panel.set_qr(
                page,
                usize::from(SETUP_CODE),
                setup.code.size,
                &setup.code.modules,
            ),
            None => panel.set_qr(page, usize::from(SETUP_CODE), 0, &[]),
        }
        panel.set_visible(page, usize::from(DISCONNECT), leavable);
        self.shown.network = Some(shown);
    }
}

/// Syncs the disks, then asks the init system to stop or restart.
fn power(action: Power) {
    // SAFETY: `sync` takes no arguments and touches no memory of ours.
    unsafe { libc::sync() };
    let program = match action {
        Power::Reboot => "/sbin/reboot",
    };
    if let Err(error) = Command::new(program).spawn() {
        eprintln!("noctum: could not run {program}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::master_volume_from_step;
    use std::{
        net::Ipv4Addr,
        path::PathBuf,
        sync::{
            MutexGuard,
            atomic::{AtomicBool, AtomicU8, Ordering},
        },
    };

    use noctum_hesper_panel::ui::{
        nav::{Buffers, Input, Instrument},
        settings::SettingChange,
        views::frame::View,
        widgets::column::Widget,
    };

    use super::*;
    use crate::settings::{TEST_LOCK, pages::pages};

    static POWERED: AtomicU8 = AtomicU8::new(0);

    fn two_ports() -> Vec<Port> {
        ["Keys", "Pads"]
            .map(|label| Port {
                path: PathBuf::from(format!("/dev/snd/{label}")),
                label: label.into(),
            })
            .into()
    }

    /// Whether the pretend board runs the setup hotspot.
    static HOTSPOT: AtomicBool = AtomicBool::new(false);

    fn addresses() -> Vec<Address> {
        let (interface, ip) = if HOTSPOT.load(Ordering::Relaxed) {
            ("wlan0", network::HOTSPOT_ADDRESS)
        } else {
            ("wlan0", Ipv4Addr::new(192, 168, 1, 23))
        };
        vec![Address {
            interface: interface.into(),
            ip,
        }]
    }

    fn credentials() -> Option<Credentials> {
        Credentials::parse("WIFI:T:WPA;S:Noctum Setup A1B2C3;P:abcdefghij0123456789;;")
    }

    fn sources() -> Sources {
        Sources {
            ports: two_ports,
            addresses,
            setup: credentials,
            power: record,
            disconnect: leave,
        }
    }

    /// How many times the Wi-Fi was left.
    static LEFT: AtomicU8 = AtomicU8::new(0);

    fn leave() {
        LEFT.fetch_add(1, Ordering::Relaxed);
    }

    fn record(action: Power) {
        match action {
            Power::Reboot => POWERED.fetch_add(1, Ordering::Relaxed),
        };
    }

    /// A settings object on a file of its own, and the turn at the process-wide
    /// settings, which lasts as long as the guard.
    fn mini(name: &str, fixed: Option<AudioOutput>) -> (Mini, PathBuf, MutexGuard<'static, ()>) {
        let turn = TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = std::env::temp_dir().join(format!("noctum-mini-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        (
            Mini::with(Store::at(path.clone()), fixed, sources()),
            path,
            turn,
        )
    }

    #[test]
    fn the_master_volume_is_kept_once_it_rests() {
        let (mut mini, path, _turn) = mini("volume", None);
        let stored = || Store::at(path.clone()).load().master_volume;
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let half = master_volume_from_step(64);
        // Full is what no choice means.
        mini.keep_volume(1.0, at(0));
        mini.keep_volume(1.0, at(5000));
        assert_eq!(stored(), None);
        // A sweep starts the wait again at every step.
        mini.keep_volume(master_volume_from_step(90), at(5000));
        mini.keep_volume(half, at(5900));
        mini.keep_volume(half, at(6800));
        assert_eq!(stored(), None);
        mini.keep_volume(half, at(6900));
        assert_eq!(stored(), Some(64));
        let again = Mini::with(Store::at(path.clone()), None, sources());
        assert_eq!(again.stored_volume(), Some(64));
    }

    fn change(page: u8, item: u8, value: u8) -> SettingChange {
        SettingChange { page, item, value }
    }

    fn panel() -> AnyPanel {
        panel_of(InstrumentKind::Hesper)
    }

    fn panel_of(kind: InstrumentKind) -> AnyPanel {
        let hesper = Instrument {
            voices: 8,
            layers: 2,
        };
        AnyPanel::new(kind, "MINI", hesper, pages(kind), false)
    }

    #[test]
    fn the_instrument_is_chosen_kept_and_read_at_the_next_start() {
        let (mut mini, path, _turn) = mini("instrument", None);
        assert_eq!(instrument::selected(), InstrumentKind::Hesper);
        assert!(mini.change(change(SYNTH, INSTRUMENT, 1)));
        assert_eq!(instrument::selected(), InstrumentKind::Selkie);
        assert!(
            !mini.change(change(SYNTH, INSTRUMENT, 2)),
            "no such instrument"
        );
        // Hesper's own settings are not Selkie's.
        assert!(!mini.change(change(AUDIO, FILTER_OVERSAMPLING, 1)));
        // Where Hesper has Multi Mode, Selkie has how changes are sent.
        assert!(mini.change(change(MIDI, PARAM_SEND, 2)));
        let stored = Store::at(path.clone()).load();
        assert_eq!(stored.multi_mode, None);
        assert_eq!(stored.param_send, Some(ParamSend::Nrpn));
        midi::select_param_send(ParamSend::default());

        instrument::select(InstrumentKind::Hesper);
        Mini::with(Store::at(path.clone()), None, sources());
        assert_eq!(instrument::selected(), InstrumentKind::Selkie);

        std::fs::write(&path, "instrument=harpsichord\n").unwrap();
        Mini::with(Store::at(path.clone()), None, sources());
        assert_eq!(instrument::selected(), InstrumentKind::Hesper);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn each_instrument_keeps_the_bank_it_lists() {
        let (mut mini, path, _turn) = mini("banks", None);
        for (kind, bank) in [(InstrumentKind::Hesper, 6), (InstrumentKind::Selkie, 2)] {
            let mut panel = panel_of(kind);
            mini.panel_changed();
            mini.refresh(&mut panel);
            panel.set_bank_filter(bank);
            mini.next_refresh = Instant::now();
            mini.refresh(&mut panel);
        }
        let stored = Store::at(path.clone()).load();
        assert_eq!((stored.bank, stored.selkie_bank), (Some(6), Some(2)));
        let mut panel = panel_of(InstrumentKind::Hesper);
        mini.panel_changed();
        mini.refresh(&mut panel);
        assert_eq!(panel.bank_filter(), 6);
        std::fs::remove_file(path).unwrap();
    }

    /// The first column of the open page of the settings view, opened from the
    /// menu and turned to `tab`.
    fn first_choice(panel: &mut AnyPanel, tab: i8) -> (Vec<String>, usize, Option<usize>) {
        struct NoHost;
        impl noctum_hesper_panel::Host for NoHost {
            fn control(&mut self, _: noctum_hesper::instrument::ControlMessage) -> bool {
                false
            }
            fn load_program(&mut self, _: u8, _: u8) -> bool {
                false
            }
        }
        for input in [
            Input::Press,
            Input::Hold,
            Input::Release,
            Input::Turn(5),
            Input::Press,
            Input::Release,
            Input::Turn(-8),
            Input::Turn(tab),
        ] {
            panel.handle(input, &mut NoHost);
        }
        let AnyPanel::Hesper(panel) = panel else {
            panic!("Hesper's panel");
        };
        let mut buffers = Buffers::default();
        let frame = panel.frame(&mut buffers).unwrap();
        let View::Settings(page) = frame.view else {
            panic!("not the settings");
        };
        let Some(Widget::Choice {
            options,
            selected,
            active,
        }) = page.columns[0].map(|column| column.widget)
        else {
            panic!("not a choice");
        };
        (
            options.iter().map(|name| name.to_string()).collect(),
            selected,
            active,
        )
    }

    #[test]
    fn the_pages_list_the_ports_there_are_and_mark_the_stored_one() {
        let (mut mini, _, _turn) = mini("ports", None);
        mini.stored.midi_port = Some("Pads".into());
        let mut panel = panel();
        mini.refresh(&mut panel);
        let (options, selected, active) = first_choice(&mut panel, MIDI as i8);
        assert_eq!(options, ["Auto", "Keys", "Pads"]);
        assert_eq!((selected, active), (2, Some(2)));
    }

    #[test]
    fn the_audio_page_marks_the_output_in_use() {
        let (mut mini, _, _turn) = mini("audio", None);
        let mut panel = panel();
        set_audio_output(AudioOutput::Usb);
        mini.refresh(&mut panel);
        let (options, selected, active) = first_choice(&mut panel, AUDIO as i8);
        assert_eq!(options, ["Onboard", "USB"]);
        assert_eq!((selected, active), (1, Some(1)));
        set_audio_output(AudioOutput::Onboard);
    }

    #[test]
    fn a_chosen_output_is_applied_and_kept_for_the_next_start() {
        let (mut mini, path, _turn) = mini("output", None);
        assert!(mini.change(change(AUDIO, OUTPUT, 1)));
        assert_eq!(audio_output(), AudioOutput::Usb);
        assert_eq!(
            Store::at(path.clone()).load().audio_output,
            Some(AudioOutput::Usb)
        );
        assert_eq!(
            Mini::with(
                Store::at(path.clone()),
                None,
                Sources {
                    ports: Vec::new,
                    ..sources()
                }
            )
            .stored_output(),
            Some(AudioOutput::Usb)
        );
        set_audio_output(AudioOutput::Onboard);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn oversampling_is_off_until_chosen_and_then_kept() {
        let (mut mini, path, _turn) = mini("oversampling", None);
        assert_eq!(oversampling::selected(), FilterOversampling::Off);
        assert!(mini.change(change(AUDIO, FILTER_OVERSAMPLING, 2)));
        assert_eq!(oversampling::selected(), FilterOversampling::X4);
        assert_eq!(
            Store::at(path.clone()).load().filter_oversampling,
            Some(FilterOversampling::X4)
        );
        assert!(!mini.change(change(AUDIO, FILTER_OVERSAMPLING, 3)));
        oversampling::select(FilterOversampling::Off);
        let _second = Mini::with(Store::at(path.clone()), None, sources());
        assert_eq!(oversampling::selected(), FilterOversampling::X4);
        oversampling::select(FilterOversampling::Off);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_variable_wins_over_the_page() {
        let (mut mini, path, _turn) = mini("override", None);
        mini.oversampling_override = Some(FilterOversampling::X2);
        assert!(!mini.change(change(AUDIO, FILTER_OVERSAMPLING, 2)));
        assert!(!path.exists());
    }

    #[test]
    fn an_image_with_one_output_refuses_to_change_it() {
        let (mut mini, path, _turn) = mini("fixed", Some(AudioOutput::Usb));
        set_audio_output(AudioOutput::Usb);
        assert!(!mini.change(change(AUDIO, OUTPUT, 0)));
        assert_eq!(audio_output(), AudioOutput::Usb);
        assert!(!path.exists());
        set_audio_output(AudioOutput::Onboard);
    }

    #[test]
    fn the_midi_port_and_channel_are_applied_and_kept() {
        let (mut mini, path, _turn) = mini("midi", None);
        let mut panel = panel();
        mini.refresh(&mut panel);

        assert!(mini.change(change(MIDI, PORT, 2)));
        assert_eq!(midi::selected_port().as_deref(), Some("Pads"));
        assert!(mini.change(change(MIDI, CHANNEL, 10)));
        assert_eq!(midi::selected_channel(), Some(9));
        assert_eq!(
            Store::at(path.clone()).load(),
            Stored {
                audio_output: None,
                midi_port: Some("Pads".into()),
                midi_channel: Some(9),
                ..Stored::default()
            }
        );

        assert!(mini.change(change(MIDI, PORT, 0)));
        assert_eq!(midi::selected_port(), None);
        assert!(mini.change(change(MIDI, CHANNEL, 0)));
        assert_eq!(midi::selected_channel(), None);
        assert!(!mini.change(change(MIDI, PORT, 3)), "no such port");
        assert!(!mini.change(change(MIDI, CHANNEL, 17)), "no such channel");

        assert_eq!(midi::multi_mode(), None);
        assert!(mini.change(change(MIDI, MULTI_MODE, 1)));
        let base = || midi::multi_mode().map(|multi_mode| multi_mode.base().number());
        assert_eq!(base(), Some(1), "from the first channel while it is all");
        assert!(mini.change(change(MIDI, CHANNEL, 10)));
        assert_eq!(base(), Some(10));
        assert_eq!(Store::at(path.clone()).load().multi_mode, Some(true));
        assert!(mini.change(change(MIDI, MULTI_MODE, 0)));
        assert!(mini.change(change(MIDI, CHANNEL, 0)));
        assert_eq!(midi::multi_mode(), None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_remote_listens_to_every_channel_on_the_synths_port_until_told_otherwise() {
        let (mut mini, path, _turn) = mini("remote-default", None);
        assert!(midi::remote_enabled());
        assert_eq!(midi::remote_channel(), None);
        assert_eq!(midi::remote_port(), None);
        let mut panel = panel();
        mini.refresh(&mut panel);
        assert!(!path.exists(), "nothing is written until something changes");
    }

    #[test]
    fn the_remotes_switch_port_and_channel_are_applied_and_kept() {
        let (mut mini, path, _turn) = mini("remote", None);
        let mut panel = panel();
        mini.refresh(&mut panel);

        assert!(mini.change(change(REMOTE, REMOTE_ENABLED, 0)));
        assert!(!midi::remote_enabled());
        assert!(mini.change(change(REMOTE, REMOTE_PORT, 2)));
        assert_eq!(midi::remote_port().as_deref(), Some("Pads"));
        assert!(mini.change(change(REMOTE, REMOTE_CHANNEL, 4)));
        assert_eq!(midi::remote_channel(), Some(3));
        let stored = Store::at(path.clone()).load();
        assert_eq!(stored.remote, Some(false));
        assert_eq!(stored.remote_port.as_deref(), Some("Pads"));
        assert_eq!(stored.remote_channel, Some(3));

        assert!(!mini.change(change(REMOTE, REMOTE_ENABLED, 2)));
        assert!(!mini.change(change(REMOTE, REMOTE_PORT, 3)), "no such port");
        assert!(!mini.change(change(REMOTE, REMOTE_CHANNEL, 17)));

        // The next start has the same.
        midi::select_remote(true);
        midi::select_remote_port(None);
        midi::select_remote_channel(None);
        let _second = Mini::with(Store::at(path.clone()), None, sources());
        assert!(!midi::remote_enabled());
        assert_eq!(midi::remote_port().as_deref(), Some("Pads"));
        assert_eq!(midi::remote_channel(), Some(3));

        assert!(mini.change(change(REMOTE, REMOTE_CHANNEL, 0)));
        assert_eq!(midi::remote_channel(), None);
        assert_eq!(Store::at(path.clone()).load().remote_channel, None);

        midi::select_remote(true);
        midi::select_remote_port(None);
        midi::select_remote_channel(None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_stored_midi_choices_are_in_effect_from_the_start() {
        let (mut first, path, _turn) = mini("restart", None);
        first.refresh(&mut panel());
        assert!(first.change(change(MIDI, PORT, 1)));
        assert!(first.change(change(MIDI, CHANNEL, 4)));
        midi::select_port(None);
        midi::select_channel(None);

        let second = Mini::with(Store::at(path.clone()), None, sources());
        assert_eq!(second.stored.midi_port.as_deref(), Some("Keys"));
        assert_eq!(midi::selected_port().as_deref(), Some("Keys"));
        assert_eq!(midi::selected_channel(), Some(3));
        midi::select_port(None);
        midi::select_channel(None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_autoload_switch_is_kept_and_told_to_the_panel() {
        let (mut mini, path, _turn) = mini("autoload", None);
        let mut panel = panel();
        mini.refresh(&mut panel);
        assert_eq!(mini.stored.autoload, None, "off until chosen");

        assert!(mini.change(change(PATCHES, AUTOLOAD, 1)));
        assert_eq!(Store::at(path.clone()).load().autoload, Some(true));
        assert!(mini.change(change(PATCHES, AUTOLOAD, 0)));
        assert_eq!(Store::at(path.clone()).load().autoload, Some(false));
        assert!(!mini.change(change(PATCHES, AUTOLOAD, 2)));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_bank_filter_is_listed_again_after_a_restart_and_kept_when_turned() {
        let (mut mini, path, _turn) = mini("bank", None);
        let mut panel = panel();
        // A start with the fourth bank kept lists it.
        mini.stored.bank = Some(4);
        mini.refresh(&mut panel);
        assert_eq!(panel.bank_filter(), 4);
        assert!(!path.exists(), "nothing is written for what was kept");

        // Turning to another bank, or to all of them, is kept.
        panel.set_bank_filter(7);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        assert_eq!(Store::at(path.clone()).load().bank, Some(7));
        panel.set_bank_filter(0);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        assert_eq!(Store::at(path.clone()).load().bank, None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_system_page_only_restarts() {
        let (mut mini, _, _turn) = mini("power", None);
        let before = POWERED.load(Ordering::Relaxed);
        assert!(mini.change(change(SYSTEM, REBOOT, 1)));
        assert_eq!(POWERED.load(Ordering::Relaxed), before + 1);
        assert!(!mini.change(change(SYSTEM, 1, 1)));
        assert!(!mini.change(change(NETWORK, ADDRESS, 1)));
    }

    #[test]
    fn what_has_not_changed_is_not_told_again() {
        let (mut mini, _, _turn) = mini("again", None);
        let mut panel = panel();
        mini.refresh(&mut panel);
        // The player browses to another port without applying.
        struct NoHost;
        impl noctum_hesper_panel::Host for NoHost {
            fn control(&mut self, _: noctum_hesper::instrument::ControlMessage) -> bool {
                false
            }
            fn load_program(&mut self, _: u8, _: u8) -> bool {
                false
            }
        }
        let (_, selected, _) = first_choice(&mut panel, MIDI as i8);
        assert_eq!(selected, 0);
        panel.handle(Input::ValueTurn(0, 2), &mut NoHost);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        let (_, selected, active) = first_choice_open(&mut panel);
        assert_eq!(
            (selected, active),
            (2, Some(0)),
            "the cursor stays where it was left"
        );
    }

    /// The words and the QR size of the network page.
    fn network_page(panel: &mut AnyPanel) -> (String, usize) {
        struct NoHost;
        impl noctum_hesper_panel::Host for NoHost {
            fn control(&mut self, _: noctum_hesper::instrument::ControlMessage) -> bool {
                false
            }
            fn load_program(&mut self, _: u8, _: u8) -> bool {
                false
            }
        }
        for input in [
            Input::Press,
            Input::Hold,
            Input::Release,
            Input::Turn(5),
            Input::Press,
            Input::Release,
            Input::Turn(-8),
            Input::Turn(i8::try_from(NETWORK).unwrap()),
        ] {
            panel.handle(input, &mut NoHost);
        }
        let AnyPanel::Hesper(panel) = panel else {
            panic!("Hesper's panel");
        };
        let mut buffers = Buffers::default();
        let frame = panel.frame(&mut buffers).unwrap();
        let View::Settings(page) = frame.view else {
            panic!("not the settings");
        };
        let Some(Widget::Text { text, .. }) = page.columns[0].map(|column| column.widget) else {
            panic!("not text");
        };
        let size = page.qr.map_or(0, |(_, code)| usize::from(code.size));
        (text.to_string(), size)
    }

    /// Refreshes until the program that makes the setup code has answered.
    fn refresh_with_the_setup_code(mini: &mut Mini, panel: &mut AnyPanel) {
        for _ in 0..200 {
            mini.next_refresh = Instant::now();
            mini.refresh(panel);
            if mini.setup.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        mini.next_refresh = Instant::now();
        mini.refresh(panel);
    }

    #[test]
    fn while_the_hotspot_is_up_the_page_says_how_to_join_it() {
        let (mut mini, _, _turn) = mini("hotspot", None);
        HOTSPOT.store(true, Ordering::Relaxed);
        let mut panel = panel();
        refresh_with_the_setup_code(&mut mini, &mut panel);
        let (words, qr) = network_page(&mut panel);
        assert_eq!(
            words,
            "Join this Wi-Fi\n*Noctum Setup A1B2C3\nPassword\n*abcdefghij0123456789\nThen open\n*192.168.53.1"
        );
        assert!(qr >= 21, "the QR code is drawn");
        HOTSPOT.store(false, Ordering::Relaxed);
    }

    #[test]
    fn on_a_network_the_page_gives_the_address_and_no_code() {
        let (mut mini, _, _turn) = mini("network", None);
        HOTSPOT.store(false, Ordering::Relaxed);
        let mut panel = panel();
        refresh_with_the_setup_code(&mut mini, &mut panel);
        assert_eq!(
			network_page(&mut panel),
			(
				"Wi-Fi\n*192.168.1.23\nChange Wi-Fi in a browser\nSetup password\n*abcdefghij0123456789"
					.to_string(),
				0
			)
		);

        // Back to the hotspot, and then to a network again.
        HOTSPOT.store(true, Ordering::Relaxed);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        assert!(network_page_words(&mut panel).starts_with("Join this Wi-Fi"));
        HOTSPOT.store(false, Ordering::Relaxed);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        assert!(network_page_words(&mut panel).starts_with("Wi-Fi\n*192.168.1.23"));
    }

    /// The Disconnect chip of the network page, which is open, and whether it is
    /// armed.
    fn disconnect_chip(panel: &mut AnyPanel) -> Option<bool> {
        // Anything the panel is told makes it draw again.
        panel.set_active(usize::from(AUDIO), usize::from(OUTPUT), 0);
        let AnyPanel::Hesper(panel) = panel else {
            panic!("Hesper's panel");
        };
        let mut buffers = Buffers::default();
        let frame = panel.frame(&mut buffers).unwrap();
        let View::Settings(page) = frame.view else {
            panic!("not the settings");
        };
        page.toggles[usize::from(DISCONNECT)].map(|chip| {
            assert_eq!(chip.label, if chip.on { "Sure?" } else { "Disconnect" });
            chip.on
        })
    }

    #[test]
    fn the_wifi_can_be_left_only_while_joined_to_a_network() {
        let (mut mini, _, _turn) = mini("leave", None);
        let mut panel = panel();

        HOTSPOT.store(true, Ordering::Relaxed);
        refresh_with_the_setup_code(&mut mini, &mut panel);
        network_page(&mut panel);
        assert_eq!(disconnect_chip(&mut panel), None, "on the hotspot");

        HOTSPOT.store(false, Ordering::Relaxed);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        assert_eq!(disconnect_chip(&mut panel), Some(false), "on a network");

        HOTSPOT.store(true, Ordering::Relaxed);
        mini.next_refresh = Instant::now();
        mini.refresh(&mut panel);
        assert_eq!(disconnect_chip(&mut panel), None, "back on the hotspot");
        HOTSPOT.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_disconnect_button_leaves_the_wifi() {
        let (mut mini, _, _turn) = mini("confirm", None);
        let before = LEFT.load(Ordering::Relaxed);
        assert!(mini.change(change(NETWORK, DISCONNECT, 1)));
        assert_eq!(LEFT.load(Ordering::Relaxed), before + 1);
    }

    /// The words of the network page, which is open.
    fn network_page_words(panel: &mut AnyPanel) -> String {
        let AnyPanel::Hesper(panel) = panel else {
            panic!("Hesper's panel");
        };
        let mut buffers = Buffers::default();
        let frame = panel.frame(&mut buffers).unwrap();
        let View::Settings(page) = frame.view else {
            panic!("not the settings");
        };
        let Some(Widget::Text { text, .. }) = page.columns[0].map(|column| column.widget) else {
            panic!("not text");
        };
        text.to_string()
    }

    /// The same page, without navigating again.
    fn first_choice_open(panel: &mut AnyPanel) -> (Vec<String>, usize, Option<usize>) {
        let AnyPanel::Hesper(panel) = panel else {
            panic!("Hesper's panel");
        };
        let mut buffers = Buffers::default();
        let frame = panel.frame(&mut buffers).unwrap();
        let View::Settings(page) = frame.view else {
            panic!("not the settings");
        };
        let Some(Widget::Choice {
            options,
            selected,
            active,
        }) = page.columns[0].map(|column| column.widget)
        else {
            panic!("not a choice");
        };
        (
            options.iter().map(|name| name.to_string()).collect(),
            selected,
            active,
        )
    }
}
