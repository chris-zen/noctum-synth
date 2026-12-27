//! MIDI ports: listing, connecting, reconnecting, and the master clock.
//!
//! Nothing here knows what the bytes mean to an instrument. Inbound messages go
//! to a handler the application supplies for each port, which takes them to an
//! [`InputReceiver`] with [`InputContext::deliver`]. Outbound bytes go through
//! [`MidiOutputHandle`], which keeps the application's own output state (`X`)
//! next to the connection so both sit under one lock.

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
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use synth_core::midi::clock::{MidiClockMode, MidiRealtimeEvent};

use crate::config::Entries;
#[cfg(any(test, feature = "test-support"))]
use crate::midi::offline::{OfflineInput, OfflineOutput, OfflinePorts};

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
    pub flags: Arc<MidiInputFlags>,
    pub clock_mode: SharedMidiClockMode,
}

impl InputContext {
    /// Takes a message of this port to the instrument that plays, as far as the
    /// clock and Forward switches of the input let it.
    ///
    /// Whoever chooses between instruments does so once for the whole message, and
    /// keeps the receivers of the others for when they play again.
    pub fn deliver(
        &self,
        receiver: &mut impl InputReceiver,
        timestamp_micros: u64,
        message: &[u8],
    ) {
        if receiver.is_echo(&self.port, message) {
            return;
        }
        let clock = match message {
            [0xf8] => Some(MidiRealtimeEvent::TimingClock { timestamp_micros }),
            [0xfa] => Some(MidiRealtimeEvent::Start),
            [0xfb] => Some(MidiRealtimeEvent::Continue),
            [0xfc] => Some(MidiRealtimeEvent::Stop),
            _ => None,
        };
        let Some(event) = clock else {
            if self.flags.forward() {
                receiver.forward(message);
            }
            receiver.receive(&self.flags, message);
            return;
        };
        if !self.flags.clock() {
            return;
        }
        let mode = self.clock_mode.get();
        // As the master, the app sends a clock of its own.
        if self.flags.forward() && mode != MidiClockMode::Master {
            receiver.forward(message);
        }
        if mode.receives_clock() {
            receiver.clock(event);
        }
    }
}

/// An instrument at one input port: what it makes of the messages. Each port has
/// one of its own, so that a message in several parts, such as an NRPN, is not
/// mixed up with that of another port.
///
/// Called on the thread of the port, which must not wait for a file or a device.
pub trait InputReceiver: Send + 'static {
    /// Whether `message` is what the instrument just sent to the device on `port`,
    /// coming back. Asked first about every message, which goes nowhere else then.
    fn is_echo(&mut self, port: &str, message: &[u8]) -> bool;

    /// Passes `message` on to the instrument's MIDI output.
    fn forward(&mut self, message: &[u8]);

    /// The clock that the instrument follows.
    fn clock(&mut self, event: MidiRealtimeEvent);

    /// Every other message. `flags` has what is left to obey: Control, Patches and
    /// the channel.
    fn receive(&mut self, flags: &MidiInputFlags, message: &[u8]);
}

/// Switches the user can change while a port stays connected.
pub struct MidiInputFlags {
    control: AtomicBool,
    patches: AtomicBool,
    forward: AtomicBool,
    clock: AtomicBool,
    /// 0 to 15 for one channel, `ALL_CHANNELS` for every channel.
    channel: AtomicU8,
}

impl MidiInputFlags {
    const ALL_CHANNELS: u8 = 0xff;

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

    /// Whether this input acts on notes, controllers and the like.
    pub fn control(&self) -> bool {
        self.control.load(Ordering::Relaxed)
    }

    /// Whether this input loads programs: Program Change and SysEx dumps.
    pub fn patches(&self) -> bool {
        self.patches.load(Ordering::Relaxed)
    }

    /// Whether this input's messages are passed on to the MIDI output.
    pub fn forward(&self) -> bool {
        self.forward.load(Ordering::Relaxed)
    }

    /// Whether this input is the clock source.
    pub fn clock(&self) -> bool {
        self.clock.load(Ordering::Relaxed)
    }

    /// Whether the synth should act on `message`. Only channel messages carry a
    /// channel; system messages are always accepted.
    pub fn accepts_channel(&self, message: &[u8]) -> bool {
        let wanted = self.channel.load(Ordering::Relaxed);
        match message.first() {
            Some(status @ 0x80..=0xef) if wanted != Self::ALL_CHANNELS => status & 0x0f == wanted,
            _ => true,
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
        }
    }

    /// Brings the connections in line with `entries`. Returns whether any
    /// connected input changed the channel it listens on, since notes held on
    /// the old channel would never see their note off.
    pub fn sync<H>(
        &mut self,
        entries: &[MidiInputEntry],
        clock_source: Option<&str>,
        clock_mode: MidiClockMode,
        connect: impl Fn(InputContext) -> H,
    ) -> bool
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        self.clock_mode.set(clock_mode);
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

        let mut channel_changed = false;
        for entry in entries {
            let is_clock_source = clock_source == Some(entry.port.as_str());
            if let Some(managed) = self.connections.get(&entry.port) {
                channel_changed |= managed.flags.sync(entry, is_clock_source);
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
            self.pending.insert(entry.port.clone(), flags.clone());

            if let Some(connection) = self.connect_port(&entry.port, flags.clone(), &connect) {
                eprintln!("MIDI connected: {}", entry.port);
                self.connections
                    .insert(entry.port.clone(), ManagedInput { connection, flags });
            }
        }
        channel_changed
    }

    /// Reconnects ports that came back, now and then. Returns whether a
    /// connected input went away, since what it held would never be let go.
    pub fn tick<H>(&mut self, connect: impl Fn(InputContext) -> H) -> bool
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        if self.last_tick.elapsed() < RECONNECT_INTERVAL {
            return false;
        }
        self.last_tick = Instant::now();
        self.available_ports = list_input_ports();

        let connected = self.connections.len();
        self.connections
            .retain(|port, _| port_is_available(port, &self.available_ports));
        let has_lost_input = self.connections.len() < connected;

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
        has_lost_input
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
        &self,
        port_name: &str,
        flags: Arc<MidiInputFlags>,
        connect: &impl Fn(InputContext) -> H,
    ) -> Option<InputConnection>
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        let handler = || {
            connect(InputContext {
                port: port_name.to_owned(),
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
    sounding_notes: SoundingNotes,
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
            sounding_notes: SoundingNotes::default(),
            channel: 0,
            on_connect,
            ext,
        }
    }

    /// Zero-based MIDI channel (0 = channel 1) of outgoing channel messages.
    pub fn channel(&self) -> u8 {
        self.channel
    }

    /// Selects [`Self::channel`], first stopping the notes held on the old one.
    /// Returns whether it changed, so the application can forget what it
    /// believes the device has.
    pub fn set_channel(&mut self, channel: u8) -> bool {
        let channel = channel.min(15);
        if self.channel == channel {
            return false;
        }
        self.release_notes();
        self.channel = channel;
        true
    }

    /// Drops the connection and what was remembered about it.
    pub fn clear(&mut self) {
        self.connection = None;
        self.recent_messages.clear();
        self.sounding_notes = SoundingNotes::default();
    }

    /// Sends `message` if connected, remembering it so that its echo can be
    /// ignored. A failed send drops the connection. Returns whether the message
    /// left.
    fn send(&mut self, message: &[u8]) -> bool {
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

    /// Sends a note off for every note the device is still playing for us.
    fn release_notes(&mut self) {
        for message in self.sounding_notes.release(self.channel) {
            self.send(&message);
        }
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

    pub fn consume_echo(&mut self, message: &[u8]) -> bool {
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

    pub fn connect(&self, port_name: Option<&str>) -> bool {
        let mut state = self.state.lock();
        // The old device would never see the note offs of keys still held.
        state.release_notes();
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
        if state.send(&[status, note, velocity.clamp(1, 127)]) {
            state.sounding_notes.start(note);
        }
    }

    /// Stops a note [`Self::send_note_on`] started. Does nothing if the device
    /// is not playing it.
    pub fn send_note_off(&self, note: u8) {
        let mut state = self.state.lock();
        let channel = state.channel;
        if let Some(message) = state.sounding_notes.stop(note, channel) {
            state.send(&message);
        }
    }

    /// Stops every note [`Self::send_note_on`] started.
    pub fn release_notes(&self) {
        self.state.lock().release_notes();
    }

    /// Whether `message` from input `input_port` is what this output just sent
    /// to the same device, coming back; if so it is forgotten and should be
    /// ignored.
    pub fn consume_echo_from(&self, input_port: &str, message: &[u8]) -> bool {
        let mut state = self.state.lock();
        let Some(output_port) = state.configured_port.as_deref() else {
            return false;
        };
        if !midi_port_names_match(input_port, output_port) {
            return false;
        }
        state.consume_echo(message)
    }
}

/// Notes the connected device is playing because this application said so.
struct SoundingNotes([bool; 128]);

impl Default for SoundingNotes {
    fn default() -> Self {
        Self([false; 128])
    }
}

impl SoundingNotes {
    fn start(&mut self, note: u8) {
        self.0[usize::from(note)] = true;
    }

    /// The note off to send for `note`, if it is sounding.
    fn stop(&mut self, note: u8, channel: u8) -> Option<[u8; 3]> {
        let sounding = self.0.get_mut(usize::from(note))?;
        std::mem::take(sounding).then_some([NOTE_OFF | channel, note, 0])
    }

    /// The note offs that silence everything, forgetting the notes.
    fn release(&mut self, channel: u8) -> Vec<[u8; 3]> {
        (0..128)
            .filter_map(|note| self.stop(note, channel))
            .collect()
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

fn midi_port_names_match(left: &str, right: &str) -> bool {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    left == right || left.contains(&right) || right.contains(&left)
}

#[cfg(test)]
mod tests {
    use crate::midi::offline::{OfflinePorts, PortEvent};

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
    fn note_off_is_sent_only_for_a_sounding_note() {
        let mut notes = SoundingNotes::default();
        assert_eq!(notes.stop(60, 0), None);
        notes.start(60);
        assert_eq!(notes.stop(60, 0), Some([0x80, 60, 0]));
        assert_eq!(notes.stop(60, 0), None);
    }

    #[test]
    fn releasing_stops_each_sounding_note_once() {
        let mut notes = SoundingNotes::default();
        notes.start(64);
        notes.start(60);
        notes.start(60);
        assert_eq!(notes.release(0), [[0x80, 60, 0], [0x80, 64, 0]]);
        assert!(notes.release(0).is_empty());
    }

    #[test]
    fn note_offs_use_the_given_channel() {
        let mut notes = SoundingNotes::default();
        notes.start(60);
        assert_eq!(notes.stop(60, 4), Some([0x84, 60, 0]));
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
    fn selected_channel_accepts_only_its_own_channel_messages() {
        let flags = flags_on_channel(Some(2));
        assert!(flags.accepts_channel(&[0x92, 60, 100]));
        assert!(!flags.accepts_channel(&[0x90, 60, 100]));
        assert!(!flags.accepts_channel(&[0x93, 60, 100]));
        // Every kind of channel message is filtered, not only notes.
        assert!(flags.accepts_channel(&[0xe2, 0, 64]));
        assert!(!flags.accepts_channel(&[0xe0, 0, 64]));
        assert!(flags.accepts_channel(&[0xb2, 1, 64]));
        assert!(!flags.accepts_channel(&[0xb0, 1, 64]));
        assert!(flags.accepts_channel(&[0xd2, 90]));
        assert!(!flags.accepts_channel(&[0xd0, 90]));
    }

    #[test]
    fn all_channels_accepts_every_channel() {
        let flags = flags_on_channel(None);
        for channel in 0..16u8 {
            assert!(flags.accepts_channel(&[0x90 | channel, 60, 100]));
        }
    }

    #[test]
    fn channel_filter_leaves_sysex_and_clock_alone() {
        let flags = flags_on_channel(Some(5));
        assert!(flags.accepts_channel(&[0xf0, 0x01, 0xf7]));
        assert!(flags.accepts_channel(&[0xf8]));
        assert!(flags.accepts_channel(&[0xfa]));
    }

    #[test]
    fn changing_channel_is_reported_once() {
        let mut entry = MidiInputEntry::new("test input");
        let flags = MidiInputFlags::from_entry(&entry, false);
        assert!(!flags.sync(&entry, false));
        entry.channel = Some(9);
        assert!(flags.sync(&entry, false));
        assert!(!flags.sync(&entry, false));
        assert!(!flags.accepts_channel(&[0x90, 60, 100]));
        assert!(flags.accepts_channel(&[0x99, 60, 100]));
    }

    #[test]
    fn the_switches_of_an_input_say_what_reaches_the_instrument() {
        use MidiClockMode::{Master, Off, Slave};
        let note: &[u8] = &[0x90, 60, 100];
        // Of the clock an instrument hears only the source, and only as a slave.
        for (forward, clock, mode, message, heard) in [
            (false, false, Off, note, &["receive"][..]),
            (true, false, Master, note, &["forward", "receive"]),
            (true, false, Slave, &[0xf8], &[]),
            (true, true, Slave, &[0xf8], &["forward", "clock"]),
            (false, true, Slave, &[0xfa], &["clock"]),
            (true, true, Off, &[0xfb], &["forward"]),
            (true, true, Master, &[0xfc], &[]),
            (true, true, Slave, &[0xfe], &["forward", "receive"]),
            (true, false, Off, &[0xf0, 1, 0xf7], &["forward", "receive"]),
        ] {
            let mut entry = MidiInputEntry::new("Keys");
            entry.forward = forward;
            let input = InputContext {
                port: entry.port.clone(),
                flags: MidiInputFlags::from_entry(&entry, clock),
                clock_mode: SharedMidiClockMode::new(mode),
            };
            let mut receiver = Listener::default();
            input.deliver(&mut receiver, 7, message);
            assert_eq!(*receiver.heard.lock(), heard, "{message:x?} in {mode:?}");

            // An echo is not even passed on.
            receiver.echo = true;
            receiver.heard.lock().clear();
            input.deliver(&mut receiver, 7, message);
            assert!(receiver.heard.lock().is_empty());
        }
    }

    /// As the app does with several instruments.
    #[test]
    fn a_port_stays_open_while_its_messages_go_to_another_instrument() {
        let devices = OfflinePorts::install();
        devices.plug("Keys");
        let selected = Arc::new(AtomicU8::new(0));
        let instruments = [Listener::default(), Listener::default()];
        let mut ports = MidiInputPorts::new();
        ports.sync(
            &[MidiInputEntry::new("Keys")],
            None,
            MidiClockMode::Off,
            |input| {
                let (selected, mut receivers) = (selected.clone(), instruments.clone());
                move |timestamp, message| {
                    let receiver = &mut receivers[usize::from(selected.load(Ordering::Relaxed))];
                    input.deliver(receiver, timestamp, message);
                }
            },
        );
        let heard = || {
            let heard = |instrument: &Listener| instrument.heard.lock().len();
            [heard(&instruments[0]), heard(&instruments[1])]
        };
        devices.play("Keys", 0, &[0x90, 60, 100]);
        assert_eq!(heard(), [1, 0]);
        selected.store(1, Ordering::Relaxed);
        devices.play("Keys", 0, &[0x80, 60, 0]);
        assert_eq!(heard(), [1, 1]);
        assert_eq!(
            devices.take_events(),
            [PortEvent::InputOpened("Keys".into())]
        );
    }

    #[test]
    fn merged_port_list_includes_missing_configured_ports() {
        let available = vec!["Port A".to_string()];
        let configured = vec!["Port B".to_string()];
        let merged = merged_port_list(&available, &configured);
        assert_eq!(merged, vec!["Port B".to_string(), "Port A".to_string()]);
    }

    fn flags_on_channel(channel: Option<u8>) -> Arc<MidiInputFlags> {
        let mut entry = MidiInputEntry::new("test input");
        entry.channel = channel;
        MidiInputFlags::from_entry(&entry, false)
    }

    /// Notes what it is asked. Clones share the notes.
    #[derive(Clone, Default)]
    struct Listener {
        echo: bool,
        heard: Arc<Mutex<Vec<&'static str>>>,
    }

    impl InputReceiver for Listener {
        fn is_echo(&mut self, _port: &str, _message: &[u8]) -> bool {
            self.echo
        }

        fn forward(&mut self, _message: &[u8]) {
            self.heard.lock().push("forward");
        }

        fn clock(&mut self, _event: MidiRealtimeEvent) {
            self.heard.lock().push("clock");
        }

        fn receive(&mut self, _flags: &MidiInputFlags, _message: &[u8]) {
            self.heard.lock().push("receive");
        }
    }
}
