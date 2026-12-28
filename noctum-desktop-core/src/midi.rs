//! MIDI ports: listing, connecting, reconnecting, and the master clock.
//!
//! Nothing here knows what the bytes mean to an instrument. Inbound messages go
//! to a handler the application supplies for each port, which takes them to an
//! [`InputReceiver`] with [`InputContext::deliver`]. That plays them and passes
//! them on to the instrument's output, as [`route`] says. Outbound bytes go through
//! [`MidiOutputHandle`], which keeps the application's own output state (`X`)
//! next to the connection so both sit under one lock. It remembers what the device
//! holds because of the app and its inputs, and ends it before the message that
//! would do so is cut off.

mod held;
#[cfg(any(test, feature = "test-support"))]
pub mod offline;
pub mod route;

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection, SendError};
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use noctum_core::midi::clock::{MidiClockMode, MidiRealtimeEvent};

#[cfg(any(test, feature = "test-support"))]
use crate::midi::offline::{OfflineInput, OfflineOutput, OfflinePorts};
use crate::{
    config::{Entries, MidiSettings},
    midi::{
        held::{Held, Players},
        route::{Heard, InputSwitches, Listening, Sender, Sent, route},
    },
};

pub use held::Player;

const RECONNECT_INTERVAL: Duration = Duration::from_millis(500);
const NOTE_ON: u8 = 0x90;
const NOTE_OFF: u8 = 0x80;
pub const MIDI_ECHO_TTL: Duration = Duration::from_secs(1);
const MIDI_ECHO_CAPACITY: usize = 128;

fn default_true() -> bool {
    true
}

/// One MIDI input port and what to do with what it sends.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MidiInputEntry {
    pub port: String,
    #[serde(default = "default_true")]
    pub control: bool,
    #[serde(default = "default_true")]
    pub patches: bool,
    #[serde(default)]
    pub forward: bool,
    /// MIDI channel to listen on, from 0 for channel 1 to 15 for channel 16.
    /// `None` listens on all channels.
    #[serde(default)]
    pub channel: Option<u8>,
    /// What a later build knows of this input, to be saved back.
    #[serde(flatten)]
    unknown: Entries,
}

impl MidiInputEntry {
    pub fn new(port: impl Into<String>) -> Self {
        Self {
            port: port.into(),
            control: true,
            patches: true,
            forward: false,
            channel: None,
            unknown: Entries::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortConnectionState {
    Connected,
    Unavailable,
    Failed,
}

pub fn merged_port_list(available: &[String], configured: &[String]) -> Vec<String> {
    let mut merged = configured.to_vec();
    for port in available {
        if !merged.iter().any(|existing| existing == port) {
            merged.push(port.clone());
        }
    }
    merged
}

pub fn list_input_ports() -> Vec<String> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(ports) = OfflinePorts::installed() {
        return ports.names();
    }
    let Ok(midi_in) = MidiInput::new("noctum-list") else {
        return Vec::new();
    };
    midi_in
        .ports()
        .iter()
        .filter_map(|port| midi_in.port_name(port).ok())
        .collect()
}

pub fn list_output_ports() -> Vec<String> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(ports) = OfflinePorts::installed() {
        return ports.names();
    }
    let Ok(midi_out) = MidiOutput::new("noctum-output-list") else {
        return Vec::new();
    };
    midi_out
        .ports()
        .iter()
        .filter_map(|port| midi_out.port_name(port).ok())
        .collect()
}

// ============================================================================
// Input
// ============================================================================

/// What an input handler is told about the port it serves.
pub struct InputContext {
    pub port: String,
    /// Who holds what this port has the MIDI output play.
    pub player: Player,
    pub flags: Arc<MidiInputFlags>,
    pub clock_mode: SharedMidiClockMode,
}

impl InputContext {
    /// Takes a message of this port to the instrument that plays, and to its MIDI
    /// output, as far as [`route`] lets it.
    ///
    /// Whoever chooses between instruments does so once for the whole message, and
    /// keeps the receivers of the others for when they play again.
    pub fn deliver(
        &self,
        receiver: &mut impl InputReceiver,
        timestamp_micros: u64,
        message: &[u8],
    ) {
        match self.pass_on(receiver, message) {
            None => {}
            Some(Heard::Patches) => receiver.patches(message),
            Some(Heard::Control) => receiver.control(message),
            Some(Heard::Clock) => match message[0] {
                0xfa => receiver.clock(MidiRealtimeEvent::Start),
                0xfb => receiver.clock(MidiRealtimeEvent::Continue),
                0xfc => receiver.clock(MidiRealtimeEvent::Stop),
                _ => receiver.clock(MidiRealtimeEvent::TimingClock { timestamp_micros }),
            },
        }
    }

    /// Sends what the output gets of `message`, and returns what the instrument
    /// hears it as.
    ///
    /// The settings are read while the output is locked: whoever changes one and
    /// then locks it knows that nothing goes out by the old one after that.
    fn pass_on(&self, receiver: &impl InputReceiver, message: &[u8]) -> Option<Heard> {
        let mut output = receiver.output().lock();
        let sender = self.flags.sender_of(message);
        let echo = output.is_echo(&self.port, message);
        // A keyboard on the same interface as the synth sends the same note off for a
        // key again and again. To take one for an echo leaves the note on, and to hear
        // an echo of it ends nothing.
        if echo && (sender == Sender::OwnSynth || !held::ends(message)) {
            return None;
        }
        let route = route(
            message,
            sender,
            self.flags.switches(),
            receiver.listening(),
            output.channel(),
            self.clock_mode.get(),
        );
        // An echo that is passed on comes back for ever.
        if let Some(sent) = route.sent
            && (!echo || output.ends_for(self.player, message, sent))
        {
            output.forward(self.player, message, sent);
        }
        route.heard
    }
}

/// An instrument at one input port: what it makes of the messages. Each port has
/// one of its own, so that a message in several parts, such as an NRPN, is not
/// mixed up with that of another port.
///
/// Called on the thread of the port, which must not wait for a file or a device.
pub trait InputReceiver: Send + 'static {
    /// What the instrument keeps with its output, the `X` of [`MidiOutputHandle`].
    type Output;

    /// Where messages are passed on to.
    fn output(&self) -> &MidiOutputHandle<Self::Output>;

    /// How the instrument takes MIDI now. Asked for each message, with the output
    /// locked.
    fn listening(&self) -> Listening;

    /// The clock that the instrument follows.
    fn clock(&mut self, event: MidiRealtimeEvent);

    /// SysEx, Bank Select or Program Change.
    fn patches(&mut self, message: &[u8]);

    /// Every other channel message.
    fn control(&mut self, message: &[u8]);
}

/// Which instruments have a port as their own input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Owners {
    pub selected: bool,
    /// The channels of the others that have it, a bit for each. If the selected one
    /// has it too, they are told apart by these.
    pub others: u16,
}

/// What a change of the inputs leaves to do for the selected instrument.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct InputChanges {
    /// An input listens to another channel now: the notes that are held on the old one
    /// never see their note off.
    pub other_channel: bool,
    /// An input is gone, with its device or by the settings. What it holds sees no
    /// end either.
    pub closed: bool,
    /// For [`MidiOutputHandle::release_input`].
    pub cut_off: Vec<CutOff>,
}

/// An input whose messages do not get to the MIDI output any more. What it has the
/// device hold has to be ended for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutOff {
    pub player: Player,
    /// Its notes, pedals and wheels.
    pub notes: bool,
    /// Its clock, with Start and Stop.
    pub clock: bool,
}

/// What of an input gets to the MIDI output.
#[derive(Clone, Copy)]
struct Passing {
    /// Its channel messages, from these channels as [`MidiInputFlags`] has them.
    notes: Option<u8>,
    clock: bool,
}

impl Passing {
    /// What is cut off when this becomes `now`, or when the port closes.
    fn cut_off(self, now: Option<Self>, player: Player) -> Option<CutOff> {
        let notes = self.notes.is_some() && self.notes != now.and_then(|now| now.notes);
        let clock = self.clock && !now.is_some_and(|now| now.clock);
        (notes || clock).then_some(CutOff {
            player,
            notes,
            clock,
        })
    }
}

/// Switches the user can change while a port stays connected.
pub struct MidiInputFlags {
    control: AtomicBool,
    patches: AtomicBool,
    forward: AtomicBool,
    clock: AtomicBool,
    /// 0 to 15 for one channel, `ALL_CHANNELS` for every channel.
    channel: AtomicU8,
    /// [`Owners`]: the channels of the others, and [`Self::SELECTED`].
    owners: AtomicU32,
}

impl MidiInputFlags {
    const ALL_CHANNELS: u8 = 0xff;
    const SELECTED: u32 = 1 << 16;

    fn channel_value(entry: &MidiInputEntry) -> u8 {
        entry
            .channel
            .filter(|channel| *channel < 16)
            .unwrap_or(Self::ALL_CHANNELS)
    }

    pub fn from_entry(entry: &MidiInputEntry, clock: bool) -> Arc<Self> {
        Arc::new(Self {
            control: AtomicBool::new(entry.control),
            patches: AtomicBool::new(entry.patches),
            forward: AtomicBool::new(entry.forward),
            clock: AtomicBool::new(clock),
            channel: AtomicU8::new(Self::channel_value(entry)),
            owners: AtomicU32::new(0),
        })
    }

    /// Returns whether the channel this input listens on changed.
    pub fn sync(&self, entry: &MidiInputEntry, clock: bool) -> bool {
        self.control.store(entry.control, Ordering::Relaxed);
        self.patches.store(entry.patches, Ordering::Relaxed);
        self.forward.store(entry.forward, Ordering::Relaxed);
        self.clock.store(clock, Ordering::Relaxed);
        self.channel
            .swap(Self::channel_value(entry), Ordering::Relaxed)
            != Self::channel_value(entry)
    }

    fn set_owners(&self, owners: Owners) {
        let selected = if owners.selected { Self::SELECTED } else { 0 };
        let owners = u32::from(owners.others) | selected;
        self.owners.store(owners, Ordering::Relaxed);
    }

    fn switches(&self) -> InputSwitches {
        let channel = self.channel.load(Ordering::Relaxed);
        InputSwitches {
            control: self.control.load(Ordering::Relaxed),
            patches: self.patches.load(Ordering::Relaxed),
            forward: self.forward.load(Ordering::Relaxed),
            clock: self.clock.load(Ordering::Relaxed),
            channel: (channel != Self::ALL_CHANNELS).then_some(channel),
        }
    }

    fn passing(&self, clock_mode: MidiClockMode) -> Passing {
        let own = self.owners.load(Ordering::Relaxed) == Self::SELECTED;
        let forward = self.forward.load(Ordering::Relaxed) && !own;
        let clock = self.clock.load(Ordering::Relaxed);
        Passing {
            notes: forward.then(|| self.channel.load(Ordering::Relaxed)),
            clock: forward && clock && clock_mode != MidiClockMode::Master,
        }
    }

    fn sender_of(&self, message: &[u8]) -> Sender {
        let owners = self.owners.load(Ordering::Relaxed);
        let of_other = match message.first() {
            Some(status @ 0x80..=0xef) => owners & (1 << (status & 0x0f)) != 0,
            _ => false,
        };
        if owners == 0 {
            Sender::Controller
        } else if owners & Self::SELECTED != 0 && !of_other {
            Sender::OwnSynth
        } else {
            Sender::OtherSynth
        }
    }
}

/// The clock mode, readable from every input callback.
#[derive(Clone)]
pub struct SharedMidiClockMode(Arc<AtomicU8>);

impl SharedMidiClockMode {
    pub fn new(mode: MidiClockMode) -> Self {
        Self(Arc::new(AtomicU8::new(mode.index() as u8)))
    }

    pub fn set(&self, mode: MidiClockMode) {
        self.0.store(mode.index() as u8, Ordering::Relaxed);
    }

    pub fn get(&self) -> MidiClockMode {
        MidiClockMode::from_index(self.0.load(Ordering::Relaxed) as usize)
    }
}

struct ManagedInput {
    #[allow(dead_code)]
    connection: InputConnection,
    flags: Arc<MidiInputFlags>,
}

/// An open input port, which closes when this is dropped.
#[allow(dead_code)]
enum InputConnection {
    Port(MidiInputConnection<()>),
    #[cfg(any(test, feature = "test-support"))]
    Offline(OfflineInput),
}

/// Keeps the configured input ports connected.
///
/// Opening a port needs a handler for what it sends. The methods that can open
/// ports take a `connect` closure that builds that handler from an
/// [`InputContext`]; the handler is called with the midir timestamp
/// (microseconds) and the raw bytes of each message.
pub struct MidiInputPorts {
    clock_mode: SharedMidiClockMode,
    connections: HashMap<String, ManagedInput>,
    pending: HashMap<String, Arc<MidiInputFlags>>,
    available_ports: Vec<String>,
    last_tick: Instant,
    /// Every port that was an input, in the order of [`Player::input`].
    players: Vec<String>,
}

impl Default for MidiInputPorts {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiInputPorts {
    pub fn new() -> Self {
        Self {
            clock_mode: SharedMidiClockMode::new(MidiClockMode::Off),
            connections: HashMap::new(),
            pending: HashMap::new(),
            available_ports: list_input_ports(),
            last_tick: Instant::now(),
            players: Vec::new(),
        }
    }

    /// Brings the connections in line with `settings`, for the instrument that is
    /// `selected`, by its folder.
    pub fn sync<H>(
        &mut self,
        settings: &MidiSettings,
        selected: &str,
        connect: impl Fn(InputContext) -> H,
    ) -> InputChanges
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        let entries = &settings.inputs;
        let clock_mode = self.clock_mode.get();
        let passed: Vec<_> = self
            .connections
            .iter()
            .map(|(port, input)| (port.clone(), input.flags.passing(clock_mode)))
            .collect();
        self.clock_mode.set(settings.clock_mode);
        let configured: HashSet<&str> = entries.iter().map(|entry| entry.port.as_str()).collect();

        // Clear the old source first so changing ports never creates a window
        // where two callback threads both feed the clock follower.
        for managed in self.connections.values() {
            managed.flags.clock.store(false, Ordering::Relaxed);
        }
        for flags in self.pending.values() {
            flags.clock.store(false, Ordering::Relaxed);
        }

        self.connections
            .retain(|port, _| configured.contains(port.as_str()));
        // Also those whose device is away, or they would open when it is back.
        self.pending
            .retain(|port, _| configured.contains(port.as_str()));

        let mut other_channel = false;
        for entry in entries {
            let is_clock_source = settings.clock_source.as_ref() == Some(&entry.port);
            let owners = settings.owners(&entry.port, selected);
            if let Some(managed) = self.connections.get(&entry.port) {
                other_channel |= managed.flags.sync(entry, is_clock_source);
                managed.flags.set_owners(owners);
                self.pending
                    .insert(entry.port.clone(), managed.flags.clone());
                continue;
            }

            let flags = self
                .pending
                .get(&entry.port)
                .cloned()
                .unwrap_or_else(|| MidiInputFlags::from_entry(entry, is_clock_source));
            flags.sync(entry, is_clock_source);
            flags.set_owners(owners);
            self.pending.insert(entry.port.clone(), flags.clone());

            if let Some(connection) = self.connect_port(&entry.port, flags.clone(), &connect) {
                eprintln!("MIDI connected: {}", entry.port);
                self.connections
                    .insert(entry.port.clone(), ManagedInput { connection, flags });
            }
        }
        let mut cut_off = Vec::new();
        let mut closed = false;
        for (port, before) in passed {
            let input = self.connections.get(&port);
            closed |= input.is_none();
            let now = input.map(|input| input.flags.passing(settings.clock_mode));
            cut_off.extend(before.cut_off(now, self.player(&port)));
        }
        InputChanges {
            other_channel,
            closed,
            cut_off,
        }
    }

    /// Closes the inputs whose device is gone, and opens those whose device is back.
    pub fn tick<H>(&mut self, connect: impl Fn(InputContext) -> H) -> InputChanges
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        if self.last_tick.elapsed() < RECONNECT_INTERVAL {
            return InputChanges::default();
        }
        self.last_tick = Instant::now();
        self.available_ports = list_input_ports();

        let mut gone = Vec::new();
        self.connections.retain(|port, _| {
            let available = port_is_available(port, &self.available_ports);
            if !available {
                gone.push(port.clone());
            }
            available
        });

        let entries: Vec<(String, Arc<MidiInputFlags>)> = self
            .pending
            .iter()
            .map(|(port, flags)| (port.clone(), flags.clone()))
            .collect();
        for (port, flags) in entries {
            if self.connections.contains_key(&port) {
                continue;
            }
            if !port_is_available(&port, &self.available_ports) {
                continue;
            }
            if let Some(connection) = self.connect_port(&port, flags.clone(), &connect) {
                eprintln!("MIDI reconnected: {port}");
                self.connections
                    .insert(port, ManagedInput { connection, flags });
            }
        }
        let cut_off = gone.iter().map(|port| CutOff {
            player: self.player(port),
            notes: true,
            clock: true,
        });
        InputChanges {
            closed: !gone.is_empty(),
            cut_off: cut_off.collect(),
            other_channel: false,
        }
    }

    /// Who an input is to the output. It stays the same when the port is opened again.
    fn player(&mut self, port: &str) -> Player {
        let index = self.players.iter().position(|known| known == port);
        Player::input(index.unwrap_or_else(|| {
            self.players.push(port.to_owned());
            self.players.len() - 1
        }))
    }

    pub fn connection_state(&self, port: &str) -> PortConnectionState {
        if !port_is_available(port, &self.available_ports) {
            return PortConnectionState::Unavailable;
        }
        if self.connections.contains_key(port) {
            PortConnectionState::Connected
        } else if self.pending.contains_key(port) {
            PortConnectionState::Failed
        } else {
            PortConnectionState::Unavailable
        }
    }

    pub fn refresh_available_ports(&mut self) {
        self.available_ports = list_input_ports();
    }

    fn connect_port<H>(
        &mut self,
        port_name: &str,
        flags: Arc<MidiInputFlags>,
        connect: &impl Fn(InputContext) -> H,
    ) -> Option<InputConnection>
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        let player = self.player(port_name);
        let handler = || {
            connect(InputContext {
                port: port_name.to_owned(),
                player,
                flags,
                clock_mode: self.clock_mode.clone(),
            })
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Some(ports) = OfflinePorts::installed() {
            return ports
                .open_input(port_name, handler)
                .map(InputConnection::Offline);
        }
        let mut midi_in = MidiInput::new("noctum").ok()?;
        midi_in.ignore(Ignore::None);
        let ports = midi_in.ports();
        let filter_lower = port_name.to_lowercase();
        let port = ports.iter().find(|port| {
            midi_in
                .port_name(port)
                .map(|name| name.to_lowercase().contains(&filter_lower))
                .unwrap_or(false)
        })?;
        let mut handler = handler();
        midi_in
            .connect(
                port,
                &format!("midi-in-{port_name}"),
                move |timestamp, message, _| handler(timestamp, message),
                (),
            )
            .ok()
            .map(InputConnection::Port)
    }
}

// ============================================================================
// Output
// ============================================================================

/// An open output port, which closes when this is dropped.
pub enum OutputConnection {
    Port(MidiOutputConnection),
    #[cfg(any(test, feature = "test-support"))]
    Offline(OfflineOutput),
}

impl OutputConnection {
    /// Opens the first port whose name has `filter` in it, in any case.
    fn open(filter: &str) -> Option<Self> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(ports) = OfflinePorts::installed() {
            return ports.open_output(filter).map(Self::Offline);
        }
        let midi_out = MidiOutput::new("noctum-output").ok()?;
        let ports = midi_out.ports();
        let filter_lower = filter.to_lowercase();
        let port = ports.iter().find(|port| {
            midi_out
                .port_name(port)
                .map(|name| name.to_lowercase().contains(&filter_lower))
                .unwrap_or(false)
        })?;
        let connection = midi_out.connect(port, "noctum-midi-output").ok()?;
        Some(Self::Port(connection))
    }

    pub fn send(&mut self, message: &[u8]) -> Result<(), SendError> {
        match self {
            Self::Port(connection) => connection.send(message),
            #[cfg(any(test, feature = "test-support"))]
            Self::Offline(connection) => connection.send(message),
        }
    }
}

/// Output connection and everything that has to change with it, plus the
/// application's own state `ext`.
pub struct MidiOutputState<X> {
    pub connection: Option<OutputConnection>,
    pub configured_port: Option<String>,
    available_ports: Vec<String>,
    last_tick: Instant,
    pub recent_messages: VecDeque<(Instant, Vec<u8>)>,
    clock_mode: MidiClockMode,
    pub output_clock_mode: MidiClockMode,
    pub master_bpm: f32,
    next_clock_deadline: Option<Instant>,
    players: Players,
    /// Zero-based MIDI channel used for every outgoing channel message.
    channel: u8,
    /// Runs once the connection is up, to bring the device up to date. It
    /// returns whether the connection survived.
    on_connect: fn(&mut MidiOutputState<X>) -> bool,
    pub ext: X,
}

impl<X> MidiOutputState<X> {
    pub fn new(ext: X, on_connect: fn(&mut MidiOutputState<X>) -> bool) -> Self {
        Self {
            connection: None,
            configured_port: None,
            available_ports: Vec::new(),
            last_tick: Instant::now(),
            recent_messages: VecDeque::new(),
            clock_mode: MidiClockMode::Off,
            output_clock_mode: MidiClockMode::Off,
            master_bpm: 120.0,
            next_clock_deadline: None,
            players: Players::default(),
            channel: 0,
            on_connect,
            ext,
        }
    }

    /// Zero-based MIDI channel (0 = channel 1) of outgoing channel messages.
    pub fn channel(&self) -> u8 {
        self.channel
    }

    /// Selects [`Self::channel`], first ending what is held on the old one.
    /// Returns whether it changed, so the application can forget what it
    /// believes the device has.
    pub fn set_channel(&mut self, channel: u8) -> bool {
        let channel = channel.min(15);
        if self.channel == channel {
            return false;
        }
        self.release_all();
        self.channel = channel;
        true
    }

    /// Drops the connection and what was remembered about it.
    pub fn clear(&mut self) {
        self.connection = None;
        self.recent_messages.clear();
        self.players.forget();
    }

    /// Sends `message` if connected, remembering it so that its echo can be
    /// ignored. A failed send drops the connection. Returns whether the message
    /// left.
    pub fn send(&mut self, message: &[u8]) -> bool {
        let Some(connection) = self.connection.as_mut() else {
            return false;
        };
        if connection.send(message).is_err() {
            self.clear();
            return false;
        }
        self.record_echo(message);
        true
    }

    /// Passes on a message of `player`, moved to another channel if `sent` says so.
    fn forward(&mut self, player: Player, message: &[u8], sent: Sent) {
        match sent {
            Sent::AsItIs => self.send_for(player, message),
            Sent::OnChannel(channel) => {
                let (moved, length) = on_channel(message, channel);
                self.send_for(player, &moved[..length]);
            }
        }
    }

    /// Whether `message`, passed on as `sent` says, ends what `player` holds.
    fn ends_for(&self, player: Player, message: &[u8], sent: Sent) -> bool {
        match sent {
            Sent::AsItIs => self.players.ends_for(player, message),
            Sent::OnChannel(channel) => {
                let (moved, length) = on_channel(message, channel);
                self.players.ends_for(player, &moved[..length])
            }
        }
    }

    fn send_for(&mut self, player: Player, message: &[u8]) {
        if self.players.admit(player, message) && self.send(message) {
            self.players.follow(player, message);
        }
    }

    fn release_all(&mut self) {
        let held = self.players.take_all();
        self.end(&held);
    }

    fn end(&mut self, held: &Held) {
        held.end(|message| {
            self.send(message);
        });
    }

    pub fn record_echo(&mut self, message: &[u8]) {
        let now = Instant::now();
        self.recent_messages
            .retain(|(sent_at, _)| now.duration_since(*sent_at) <= MIDI_ECHO_TTL);
        if self.recent_messages.len() >= MIDI_ECHO_CAPACITY {
            self.recent_messages.pop_front();
        }
        self.recent_messages.push_back((now, message.to_vec()));
    }

    /// Whether `message` from input `input_port` is what this output just sent
    /// to the same device, coming back; if so it is forgotten and should be
    /// ignored.
    fn is_echo(&mut self, input_port: &str, message: &[u8]) -> bool {
        let same_device = self
            .configured_port
            .as_deref()
            .is_some_and(|output_port| midi_port_names_match(input_port, output_port));
        same_device && self.consume_echo(message)
    }

    fn consume_echo(&mut self, message: &[u8]) -> bool {
        let now = Instant::now();
        self.recent_messages
            .retain(|(sent_at, _)| now.duration_since(*sent_at) <= MIDI_ECHO_TTL);
        let Some(index) = self
            .recent_messages
            .iter()
            .position(|(_, sent)| sent == message)
        else {
            return false;
        };
        self.recent_messages.remove(index);
        true
    }

    pub fn master_clock_period(&self) -> Duration {
        Duration::from_secs_f64(60.0 / (f64::from(self.master_bpm.clamp(30.0, 250.0)) * 24.0))
    }
}

/// Cloneable MIDI output connection shared by every UI-facing control handle.
pub struct MidiOutputHandle<X> {
    state: Arc<Mutex<MidiOutputState<X>>>,
}

impl<X> Clone for MidiOutputHandle<X> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }
}

impl<X: Send + 'static> MidiOutputHandle<X> {
    pub fn new(ext: X, on_connect: fn(&mut MidiOutputState<X>) -> bool) -> Self {
        let state = Arc::new(Mutex::new(MidiOutputState::new(ext, on_connect)));
        spawn_master_clock_worker(&state);
        Self { state }
    }
}

impl<X> MidiOutputHandle<X> {
    /// Locks the output state, for the application's own sends.
    pub fn lock(&self) -> MutexGuard<'_, MidiOutputState<X>> {
        self.state.lock()
    }

    /// Closes the output and opens the port with `port_name` in its name, if there is
    /// one. The old device first gets the end of all it holds, and nothing after that.
    ///
    /// With `None` this is how an instrument lets go of its hardware, when the app
    /// closes or another instrument is selected.
    pub fn connect(&self, port_name: Option<&str>) -> bool {
        let mut state = self.state.lock();
        state.release_all();
        state.configured_port = port_name.map(str::to_owned);
        Self::connect_locked(&mut state)
    }

    fn connect_locked(state: &mut MidiOutputState<X>) -> bool {
        let Some(filter) = state.configured_port.as_deref() else {
            state.clear();
            return true;
        };
        let Some(connection) = OutputConnection::open(filter) else {
            state.clear();
            return false;
        };
        state.connection = Some(connection);
        (state.on_connect)(state)
    }

    pub fn is_connected(&self) -> bool {
        self.state.lock().connection.is_some()
    }

    pub fn connection_state(&self) -> PortConnectionState {
        let state = self.state.lock();
        let Some(port) = state.configured_port.as_deref() else {
            return PortConnectionState::Unavailable;
        };
        if !port_is_available(port, &state.available_ports) {
            return PortConnectionState::Unavailable;
        }
        if state.connection.is_some() {
            PortConnectionState::Connected
        } else {
            PortConnectionState::Failed
        }
    }

    pub fn tick(&self) {
        let mut state = self.state.lock();
        if state.last_tick.elapsed() < RECONNECT_INTERVAL {
            return;
        }
        state.last_tick = Instant::now();
        state.available_ports = list_output_ports();
        if let Some(port) = state.configured_port.as_deref() {
            if !port_is_available(port, &state.available_ports) {
                state.clear();
                return;
            }
            if state.connection.is_none() {
                let _ = Self::connect_locked(&mut state);
            }
        }
    }

    pub fn refresh_available_ports(&self) {
        self.state.lock().available_ports = list_output_ports();
    }

    pub fn set_clock_mode(&self, mode: MidiClockMode) {
        let mut state = self.state.lock();
        if state.clock_mode != mode {
            state.clock_mode = mode;
            state.next_clock_deadline = None;
        }
    }

    pub fn set_master_bpm(&self, bpm: f32) {
        self.state.lock().master_bpm = bpm.clamp(30.0, 250.0);
    }

    pub fn send_raw(&self, message: &[u8]) {
        self.state.lock().send(message);
    }

    /// Starts a note played by this application, on the output's channel.
    /// The handle stops it if the port changes before [`Self::send_note_off`].
    pub fn send_note_on(&self, note: u8, velocity: u8) {
        if note > 127 {
            return;
        }
        let mut state = self.state.lock();
        let status = NOTE_ON | state.channel;
        state.send_for(Player::APP, &[status, note, velocity.clamp(1, 127)]);
    }

    /// Stops a note [`Self::send_note_on`] started. Does nothing if the device
    /// is not playing it.
    pub fn send_note_off(&self, note: u8) {
        let mut state = self.state.lock();
        let channel = state.channel;
        if note <= 127 && state.players.holds_note(Player::APP, channel, note) {
            state.send_for(Player::APP, &[NOTE_OFF | channel, note, 0]);
        }
    }

    /// Ends all that the device holds because of this application, its inputs
    /// included: the notes, then pedals up and wheels at rest, and Stop if a Start was
    /// passed on.
    pub fn release_all(&self) {
        self.state.lock().release_all();
    }

    /// Ends the notes among these. Pedals, wheels and the clock stay.
    pub fn release_notes(&self) {
        let mut state = self.state.lock();
        let held = state.players.take_notes();
        state.end(&held);
    }

    /// Ends what an input holds, except what the application or another input holds
    /// too.
    pub fn release_input(&self, cut_off: CutOff) {
        let mut state = self.state.lock();
        if cut_off.notes {
            let held = state.players.take_played(cut_off.player);
            state.end(&held);
        }
        if cut_off.clock {
            let held = state.players.take_running(cut_off.player);
            state.end(&held);
        }
    }

    /// Ends the notes, pedals and wheels of all inputs, for when their channels are
    /// moved to others than before.
    pub fn release_inputs(&self) {
        let mut state = self.state.lock();
        let held = state.players.take_played_by_inputs();
        state.end(&held);
    }
}

fn port_is_available(port: &str, available_ports: &[String]) -> bool {
    let port_lower = port.to_lowercase();
    available_ports.iter().any(|name| {
        name.to_lowercase().contains(&port_lower) || port_lower.contains(&name.to_lowercase())
    })
}

fn spawn_master_clock_worker<X: Send + 'static>(state: &Arc<Mutex<MidiOutputState<X>>>) {
    let weak = Arc::downgrade(state);
    let _ = thread::Builder::new()
        .name("midi-clock-master".to_owned())
        .spawn(move || {
            loop {
                let Some(state) = weak.upgrade() else {
                    return;
                };
                let sleep_for = {
                    let mut state = state.lock();
                    if state.clock_mode != MidiClockMode::Master || state.connection.is_none() {
                        state.next_clock_deadline = None;
                        Duration::from_millis(10)
                    } else {
                        let now = Instant::now();
                        let deadline = state.next_clock_deadline.unwrap_or(now);
                        if now >= deadline {
                            let sent = state
                                .connection
                                .as_mut()
                                .is_some_and(|connection| connection.send(&[0xf8]).is_ok());
                            if sent {
                                state.record_echo(&[0xf8]);
                            } else {
                                state.clear();
                            }
                            let period = state.master_clock_period();
                            let next = deadline + period;
                            state.next_clock_deadline =
                                Some(if next <= now { now + period } else { next });
                        }
                        state
                            .next_clock_deadline
                            .unwrap_or(now + Duration::from_millis(1))
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(5))
                    }
                };
                thread::sleep(sleep_for.max(Duration::from_micros(100)));
            }
        });
}

/// A channel message on another channel, and its length.
fn on_channel(message: &[u8], channel: u8) -> ([u8; 3], usize) {
    let mut moved = [0; 3];
    let length = message.len().min(moved.len());
    moved[..length].copy_from_slice(&message[..length]);
    moved[0] = moved[0] & 0xf0 | channel;
    (moved, length)
}

fn midi_port_names_match(left: &str, right: &str) -> bool {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    left == right || left.contains(&right) || right.contains(&left)
}

#[cfg(test)]
mod tests {
    use crate::{
        config::OwnInput,
        midi::offline::{OfflinePorts, PortEvent},
    };

    use super::*;

    fn test_output_state() -> MidiOutputState<()> {
        MidiOutputState::new((), |_| true)
    }

    #[test]
    fn master_clock_period_is_24_ppqn() {
        let mut state = test_output_state();
        state.master_bpm = 120.0;
        assert!((state.master_clock_period().as_secs_f64() - 1.0 / 48.0).abs() < 1.0e-9);
        state.master_bpm = 60.0;
        assert!((state.master_clock_period().as_secs_f64() - 1.0 / 24.0).abs() < 1.0e-9);
    }

    #[test]
    fn midi_echo_cache_consumes_only_matching_recent_output() {
        let mut state = test_output_state();
        state.record_echo(&[0xf0, 0x01, 0xf7]);

        assert!(!state.consume_echo(&[0x90, 60, 100]));
        assert!(state.consume_echo(&[0xf0, 0x01, 0xf7]));
        assert!(!state.consume_echo(&[0xf0, 0x01, 0xf7]));
    }

    #[test]
    fn midi_echo_cache_does_not_consume_expired_output() {
        let mut state = test_output_state();
        state.recent_messages.push_back((
            Instant::now() - MIDI_ECHO_TTL - Duration::from_millis(1),
            vec![0xb0, 14, 90],
        ));

        assert!(!state.consume_echo(&[0xb0, 14, 90]));
        assert!(state.recent_messages.is_empty());
    }

    #[test]
    fn a_note_of_the_app_is_ended_once_and_only_if_it_sounds() {
        let (devices, output) = connected_output();
        output.send_note_off(60);
        output.send_note_on(60, 100);
        output.send_note_off(60);
        output.send_note_off(60);
        for note in [64, 60, 60, 200] {
            output.send_note_on(note, 100);
        }
        output.lock().set_channel(4);
        output.release_all();
        output.send_note_on(60, 100);
        output.send_note_off(60);
        assert_eq!(
            sent(&devices),
            [
                [0x90, 60, 100],
                [0x80, 60, 0],
                [0x90, 64, 100],
                [0x90, 60, 100],
                [0x90, 60, 100],
                [0x80, 60, 0],
                [0x80, 64, 0],
                [0x94, 60, 100],
                [0x84, 60, 0],
            ]
        );
    }

    #[test]
    fn output_channel_changes_are_reported_once_and_clamped() {
        let mut state = test_output_state();
        assert_eq!(state.channel(), 0);
        assert!(!state.set_channel(0));
        assert!(state.set_channel(4));
        assert!(!state.set_channel(4));
        assert_eq!(state.channel(), 4);
        assert!(state.set_channel(99));
        assert_eq!(state.channel(), 15);
    }

    #[test]
    fn changing_channel_is_reported_once() {
        let mut entry = MidiInputEntry::new("test input");
        let flags = MidiInputFlags::from_entry(&entry, false);
        assert!(!flags.sync(&entry, false));
        entry.channel = Some(9);
        assert!(flags.sync(&entry, false));
        assert!(!flags.sync(&entry, false));
        assert_eq!(flags.switches().channel, Some(9));
    }

    #[test]
    fn the_switches_of_an_input_say_what_reaches_the_instrument() {
        use MidiClockMode::{Master, Off, Slave};
        let devices = OfflinePorts::install();
        devices.plug("Synth");
        let mut receiver = Listener::new();
        assert!(receiver.output.connect(Some("Synth")));
        let note: &[u8] = &[0x90, 60, 100];
        // Of the clock an instrument hears only the source, and only as a slave.
        for (forward, clock, mode, message, heard) in [
            (false, false, Off, note, &["control"][..]),
            (true, false, Master, note, &["sent", "control"]),
            (true, false, Slave, &[0xf8], &[]),
            (true, true, Slave, &[0xf8], &["sent", "clock"]),
            (false, true, Slave, &[0xfa], &["clock"]),
            (true, true, Off, &[0xfb], &["sent"]),
            (true, true, Master, &[0xfc], &[]),
            (true, true, Slave, &[0xfe], &["sent"]),
            (true, false, Off, &[0xf0, 1, 0xf7], &["sent", "patches"]),
        ] {
            let mut entry = MidiInputEntry::new("Keys");
            entry.forward = forward;
            let input = InputContext {
                port: entry.port.clone(),
                player: Player::input(0),
                flags: MidiInputFlags::from_entry(&entry, clock),
                clock_mode: SharedMidiClockMode::new(mode),
            };
            devices.take_events();
            input.deliver(&mut receiver, 7, message);
            let mut happened = Vec::new();
            if !devices.take_events().is_empty() {
                happened.push("sent");
            }
            happened.append(&mut receiver.heard.lock());
            assert_eq!(happened, heard, "{message:x?} in {mode:?}");

            // An echo is not even passed on.
            let echo = InputContext {
                port: "Synth".to_owned(),
                ..input
            };
            receiver.output.lock().record_echo(message);
            echo.deliver(&mut receiver, 7, message);
            assert!(devices.take_events().is_empty());
            assert!(receiver.heard.lock().is_empty());
        }
    }

    /// As the app does with several instruments.
    #[test]
    fn an_input_plays_the_selected_instrument_and_its_hardware_alone() {
        let devices = OfflinePorts::install();
        for port in ["Keys", "Synth 0", "Synth 1"] {
            devices.plug(port);
        }
        let selected = Arc::new(AtomicU8::new(0));
        let instruments = [Listener::new(), Listener::new()];
        let mut settings = MidiSettings {
            clock_mode: MidiClockMode::Slave,
            clock_source: Some("Keys".into()),
            ..MidiSettings::default()
        };
        for port in ["Keys", "Synth 0", "Synth 1"] {
            settings.add_input(port.into());
        }
        for (index, instrument) in ["0", "1"].into_iter().enumerate() {
            settings.choose_output(instrument, Some(format!("Synth {instrument}")));
            settings.output_mut(instrument).channel = index as u8 + 4;
            let mut output = instruments[index].output.lock();
            output.set_channel(index as u8 + 4);
        }
        for input in &mut settings.inputs {
            input.forward = true;
        }
        let mut ports = MidiInputPorts::new();
        let mut select = |index: u8| {
            for (instrument, listener) in (0..).zip(&instruments) {
                let port = format!("Synth {instrument}");
                let port = (instrument == index).then_some(port.as_str());
                assert!(listener.output.connect(port));
            }
            selected.store(index, Ordering::Relaxed);
            ports.sync(&settings, &index.to_string(), |input| {
                let (selected, mut receivers) = (selected.clone(), instruments.clone());
                move |timestamp, message| {
                    let receiver = &mut receivers[usize::from(selected.load(Ordering::Relaxed))];
                    input.deliver(receiver, timestamp, message);
                }
            });
            devices.take_events()
        };
        let play = |port: &str, message: &[u8]| {
            devices.play(port, 0, message);
            let heard = instruments
                .each_ref()
                .map(|i| i.heard.lock().drain(..).count());
            let sent = devices.take_events();
            (
                heard,
                sent.iter().map(PortEvent::to_string).collect::<Vec<_>>(),
            )
        };

        select(0);
        let knob = [0xb0, 74, 9];
        assert_eq!(
            play("Keys", &[0x90, 60, 100]),
            ([1, 0], vec!["Synth 0 gets [94, 3c, 64]".to_owned()])
        );
        assert_eq!(
            play("Keys", &[0xf8]),
            ([1, 0], vec!["Synth 0 gets [f8]".to_owned()])
        );
        assert_eq!(play("Synth 0", &knob), ([1, 0], vec![]));
        assert_eq!(play("Synth 1", &knob), ([0, 0], vec![]));

        let events = select(1);
        let of_input = |event: &PortEvent| event.to_string().contains("input");
        assert!(!events.iter().any(of_input), "the inputs stay open");
        assert_eq!(
            play("Keys", &[0x80, 60, 0]),
            ([0, 1], vec!["Synth 1 gets [85, 3c, 00]".to_owned()])
        );
        assert_eq!(play("Synth 1", &knob), ([0, 1], vec![]));
        assert_eq!(play("Synth 0", &knob), ([0, 0], vec![]));
        assert_eq!(
            play("Synth 0", &[0x90, 60, 9]),
            ([0, 1], vec!["Synth 1 gets [95, 3c, 09]".to_owned()])
        );
    }

    #[test]
    fn a_new_output_or_channel_gets_nothing_of_what_the_old_one_holds() {
        let (devices, output) = connected_output();
        devices.plug("Other Synth");
        let hold = |player: Player| {
            for message in [&[0x90, 60, 9][..], &[0xb0, 64, 127], &[0xfa]] {
                let sent = match message[0] {
                    0xfa => Sent::AsItIs,
                    _ => Sent::OnChannel(output.lock().channel()),
                };
                output.lock().forward(player, message, sent);
            }
        };
        hold(Player::input(0));
        output.send_note_on(60, 100);
        devices.take_events();

        output.lock().set_channel(1);
        let ended: [&[u8]; 3] = [&[0x80, 60, 0], &[0xb0, 64, 0], &[0xfc]];
        assert_eq!(sent(&devices), ended);
        hold(Player::input(3));
        devices.take_events();
        output.connect(Some("Other Synth"));
        let events: Vec<_> = devices
            .take_events()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            events,
            [
                "Synth gets [81, 3c, 00]",
                "Synth gets [b1, 40, 00]",
                "Synth gets [fc]",
                "open output Other Synth",
                "close output Synth",
            ]
        );
        output.connect(None);
        let closed = PortEvent::OutputClosed("Other Synth".into());
        assert_eq!(devices.take_events(), [closed]);
    }

    #[test]
    fn a_key_released_after_its_note_was_ended_leaves_the_note_of_the_app() {
        let (devices, output) = connected_output();
        let keys = Player::input(0);
        let play = |message| output.lock().forward(keys, message, Sent::OnChannel(0));
        play(&[0x90, 60, 9]);
        let cut_off = |notes, clock| CutOff {
            player: keys,
            notes,
            clock,
        };
        output.release_input(cut_off(true, true));
        output.send_note_on(60, 100);
        play(&[0x80, 60, 0]);
        play(&[0x90, 62, 0]);
        output.release_input(cut_off(true, true));
        output.send_note_off(60);
        assert_eq!(
            sent(&devices),
            [
                [0x90, 60, 9],
                [0x80, 60, 0],
                [0x90, 60, 100],
                [0x90, 62, 0],
                [0x80, 60, 0],
            ]
        );
    }

    #[test]
    fn an_input_that_is_not_passed_on_any_more_is_cut_off() {
        let devices = OfflinePorts::install();
        for port in ["Keys", "Synth"] {
            devices.plug(port);
        }
        let mut settings = MidiSettings {
            clock_mode: MidiClockMode::Slave,
            clock_source: Some("Keys".into()),
            ..MidiSettings::default()
        };
        settings.add_input("Keys".into());
        settings.inputs[0].forward = true;
        type Change = fn(&mut MidiSettings);
        let changes: [(Change, bool, bool); 9] = [
            (|midi| midi.inputs[0].forward = false, true, true),
            (|midi| midi.inputs.clear(), true, true),
            (|midi| midi.inputs[0].channel = Some(1), true, false),
            (|midi| midi.clock_source = None, false, true),
            (|midi| midi.clock_mode = MidiClockMode::Master, false, true),
            (
                |midi| midi.output_mut("a").own_input = OwnInput::Port("Keys".into()),
                true,
                true,
            ),
            // These leave what is passed on.
            (|midi| midi.clock_mode = MidiClockMode::Off, false, false),
            (|midi| midi.inputs[0].control = false, false, false),
            (
                |midi| midi.output_mut("b").own_input = OwnInput::Port("Keys".into()),
                false,
                false,
            ),
        ];
        for (index, (change, notes, clock)) in changes.into_iter().enumerate() {
            let mut ports = MidiInputPorts::new();
            let mut settings = settings.clone();
            let mut follow = |settings: &MidiSettings| ports.sync(settings, "a", |_| |_, _: &_| {});
            assert_eq!(follow(&settings), InputChanges::default());
            assert_eq!(follow(&settings), InputChanges::default());
            change(&mut settings);
            let cut_off = CutOff {
                player: Player::input(0),
                notes,
                clock,
            };
            let expected: &[_] = if notes || clock { &[cut_off] } else { &[] };
            let changes = follow(&settings);
            assert_eq!(changes.cut_off, expected, "change {index}");
            assert_eq!(changes.closed, settings.inputs.is_empty(), "change {index}");
            assert_eq!(follow(&settings), InputChanges::default());
        }
    }

    /// On one port, only their channels tell the synths apart.
    #[test]
    fn synths_that_share_an_input_are_told_apart_by_their_channels() {
        let flags = MidiInputFlags::from_entry(&MidiInputEntry::new("Interface"), false);
        let sender = |message: &[u8]| flags.sender_of(message);
        assert_eq!(sender(&[0x90, 60, 1]), Sender::Controller);
        flags.set_owners(Owners {
            selected: true,
            others: 1 << 2,
        });
        assert_eq!(sender(&[0x90, 60, 1]), Sender::OwnSynth);
        assert_eq!(sender(&[0x92, 60, 1]), Sender::OtherSynth);
        assert_eq!(sender(&[0xf0, 1, 0xf7]), Sender::OwnSynth);
        flags.set_owners(Owners {
            selected: false,
            others: 1 << 2,
        });
        assert_eq!(sender(&[0x90, 60, 1]), Sender::OtherSynth);
        assert_eq!(sender(&[0xf8]), Sender::OtherSynth);
    }

    #[test]
    fn merged_port_list_includes_missing_configured_ports() {
        let available = vec!["Port A".to_string()];
        let configured = vec!["Port B".to_string()];
        let merged = merged_port_list(&available, &configured);
        assert_eq!(merged, vec!["Port B".to_string(), "Port A".to_string()]);
    }

    fn connected_output() -> (OfflinePorts, MidiOutputHandle<()>) {
        let devices = OfflinePorts::install();
        devices.plug("Synth");
        let output = MidiOutputHandle::new((), |_| true);
        assert!(output.connect(Some("Synth")));
        (devices, output)
    }

    /// The messages that went out since the last look.
    fn sent(devices: &OfflinePorts) -> Vec<Vec<u8>> {
        let events = devices.take_events().into_iter();
        let sent = events.filter_map(|event| match event {
            PortEvent::Sent(_, message) => Some(message),
            _ => None,
        });
        sent.collect()
    }

    /// Notes what it is told. Clones share the notes and the output.
    #[derive(Clone)]
    struct Listener {
        output: MidiOutputHandle<()>,
        heard: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Listener {
        fn new() -> Self {
            Self {
                output: MidiOutputHandle::new((), |_| true),
                heard: Arc::default(),
            }
        }
    }

    impl InputReceiver for Listener {
        type Output = ();

        fn output(&self) -> &MidiOutputHandle<()> {
            &self.output
        }

        fn listening(&self) -> Listening {
            Listening {
                parts: None,
                is_own_sysex: |_| true,
            }
        }

        fn clock(&mut self, _event: MidiRealtimeEvent) {
            self.heard.lock().push("clock");
        }

        fn patches(&mut self, _message: &[u8]) {
            self.heard.lock().push("patches");
        }

        fn control(&mut self, _message: &[u8]) {
            self.heard.lock().push("control");
        }
    }
}
