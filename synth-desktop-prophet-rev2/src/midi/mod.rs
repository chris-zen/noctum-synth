//! Prophet Rev2 MIDI: what the bytes on the ports mean.
//!
//! `synth_desktop_core::midi` opens, lists and reconnects the ports and knows nothing about the
//! instrument. This module supplies the inbound handler it connects to each
//! port (NRPN, CC, SysEx and clock decoding into engine control messages) and
//! the outbound state for the Rev2 (NRPN encoding and the cached patch).

use std::collections::HashMap;
use wmidi::MidiMessage;

use synth_core::midi::clock::{MidiClockMode, MidiRealtimeEvent};
use synth_desktop_core::{
    library::LibraryPath,
    midi::{
        InputContext, MidiInputEntry, MidiInputFlags, MidiInputPorts,
        MidiOutputHandle as PortOutput, MidiOutputState, PortConnectionState, SharedMidiClockMode,
    },
};
use synth_prophet::{
    program::ProgramData,
    prophet_08::midi as p08,
    rev2::{
        AmpParam, LayerId, LayerMode, LayerParam, LayerSequence, LayerTarget, ModDestination,
        ModRoute, ModSource, ModulationParam, ParamId, Patch, SequenceClear, SequenceUpdate,
        midi as rev2,
    },
};

use crate::{engine::SynthEngineControl, patch_store};

/// The Rev2's side of the MIDI output: how values are encoded and what the
/// device was last told.
pub struct Rev2Output {
    encoder: rev2::ControllerEncoder,
    last_nrpn_values: HashMap<u16, u16>,
    desired_patch: Option<Patch>,
    selected_layer: LayerId,
}

type OutputState = MidiOutputState<Rev2Output>;

/// MIDI output connection shared by every UI-facing control handle.
#[derive(Clone)]
pub struct MidiOutputHandle {
    port: PortOutput<Rev2Output>,
}

impl Default for MidiOutputHandle {
    fn default() -> Self {
        Self {
            port: PortOutput::new(
                Rev2Output {
                    encoder: rev2::ControllerEncoder::default(),
                    last_nrpn_values: HashMap::new(),
                    desired_patch: None,
                    selected_layer: LayerId::A,
                },
                bring_device_up_to_date,
            ),
        }
    }
}

impl std::ops::Deref for MidiOutputHandle {
    type Target = PortOutput<Rev2Output>;

    fn deref(&self) -> &Self::Target {
        &self.port
    }
}

/// Runs when the output connects. The NRPN cache starts empty on every new
/// connection (it is not cleared when a connection drops, because nothing is
/// sent without one).
fn bring_device_up_to_date(state: &mut OutputState) -> bool {
    state.ext.last_nrpn_values.clear();
    if !send_output_clock_mode(state) {
        return false;
    }
    resend_desired_patch(state)
}

/// Where in the library a received program is stored.
pub(crate) fn midi_program_import_path(program: &ProgramData) -> Option<LibraryPath> {
    let title = program.patch().layer_a.name.as_str();
    match program {
        ProgramData::Rev2(program) if program.bank < 4 => {
            patch_store::factory_patch_path(program.bank + 1, program.program + 1, title)
        }
        ProgramData::Rev2(_) => patch_store::import_path(title),
        ProgramData::P08(program) if program.bank <= 1 => {
            patch_store::factory_patch_path(program.bank + 5, program.program + 1, title)
        }
        ProgramData::P08(_) => None,
    }
}

impl MidiOutputHandle {
    /// Selects the zero-based MIDI channel (0 = channel 1) for outgoing channel
    /// messages.
    pub fn set_channel(&self, channel: u8) {
        let mut state = self.port.lock();
        if !state.set_channel(channel) {
            return;
        }
        // The receiver may be in a different state on its other channel, so
        // forget what we believe it has and re-announce the clock mode there.
        state.ext.last_nrpn_values.clear();
        if state.connection.is_some() {
            let _ = send_output_clock_mode(&mut state);
        }
    }

    pub fn set_output_clock_mode(&self, mode: MidiClockMode) -> bool {
        let mut state = self.port.lock();
        state.output_clock_mode = mode;
        state.connection.is_none() || send_output_clock_mode(&mut state)
    }

    pub fn send_master_volume(&self, volume: f32) {
        let mut state = self.port.lock();
        let channel = state.channel();
        let mut message = [0_u8; 3];
        state.ext.encoder.master_volume(channel, volume, |encoded| {
            message = encoded;
        });
        send_controller_messages(&mut state, core::slice::from_ref(&message));
    }

    pub fn cached_patch(&self) -> Option<Patch> {
        self.port.lock().ext.desired_patch.clone()
    }

    pub fn send_param(&self, layer: LayerId, param: ParamId, value: f32) {
        let mut state = self.port.lock();
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch.layer_mut(layer).set_param(param, value);
        }
        if param == ParamId::Amp(AmpParam::PanModMode) {
            state.ext.selected_layer = layer;
            // CC 10 is edit-targeted on the Rev2, so explicitly select the
            // requested layer even when our cached selection already matches.
            state.ext.last_nrpn_values.remove(&4190);
            send_selected_layer(&mut state);
        }
        let channel = state.channel();
        let mut messages = [[0_u8; 3]; 4];
        let mut len = 0;
        if !state
            .ext
            .encoder
            .param_for_layer(channel, layer, param, value, |message| {
                messages[len] = message;
                len += 1;
            })
        {
            return;
        }
        if param == ParamId::Amp(AmpParam::PanModMode) {
            send_controller_messages(&mut state, &messages[..len]);
        } else {
            send_messages(&mut state, &messages[..len]);
        }
    }

    pub fn send_sequencer_running(&self, layer: LayerId, running: bool) {
        let mut state = self.port.lock();
        let channel = state.channel();
        let mut messages = [[0_u8; 3]; 4];
        let mut len = 0;
        state
            .ext
            .encoder
            .sequencer_running(channel, layer, running, |message| {
                messages[len] = message;
                len += 1;
            });
        send_controller_messages(&mut state, &messages[..len]);
    }

    pub fn send_sequencer_recording(&self, layer: LayerId, recording: bool) {
        let mut state = self.port.lock();
        let channel = state.channel();
        let mut messages = [[0_u8; 3]; 4];
        let mut len = 0;
        state
            .ext
            .encoder
            .sequencer_recording(channel, layer, recording, |message| {
                messages[len] = message;
                len += 1;
            });
        send_controller_messages(&mut state, &messages[..len]);
    }

    pub fn send_sequence(&self, layer: LayerId, update: SequenceUpdate) {
        let mut state = self.port.lock();
        let channel = state.channel();
        let updates = match state.ext.desired_patch.as_mut() {
            Some(patch) => apply_for_device(&mut patch.layer_mut(layer).sequence, update),
            None => vec![update],
        };
        for update in updates {
            let mut messages = [[0_u8; 3]; 8];
            let mut len = 0;
            state
                .ext
                .encoder
                .sequence(channel, layer, update, |message| {
                    messages[len] = message;
                    len += 1;
                });
            send_messages(&mut state, &messages[..len]);
        }
    }

    /// Records a sequencer edit the device already has.
    pub fn cache_sequence(&self, target: LayerTarget, update: SequenceUpdate) {
        let mut state = self.port.lock();
        let Some(layer) = LayerId::from_target(target, state.ext.selected_layer) else {
            return;
        };
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch.layer_mut(layer).sequence.apply(update);
        }
    }

    pub fn clear_sequence(&self, layer: LayerId, section: SequenceClear) {
        let mut state = self.port.lock();
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            match section {
                SequenceClear::Gated => {
                    patch.layer_mut(layer).sequence.gated =
                        synth_prophet::rev2::GatedSequence::default();
                }
                SequenceClear::Polyphonic => {
                    patch.layer_mut(layer).sequence.poly =
                        synth_prophet::rev2::PolySequence::default();
                }
            }
        }
        let _ = resend_desired_patch(&mut state);
    }

    pub fn send_modulation(
        &self,
        layer: LayerId,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    ) {
        let mut state = self.port.lock();
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch
                .layer_mut(layer)
                .set_modulation(route, enabled, source, destination, amount);
        }
        if state.connection.is_none() {
            return;
        }
        let channel = state.channel();
        let mut messages = [[0_u8; 3]; 12];
        let mut len = 0;
        state.ext.encoder.modulation_for_layer(
            channel,
            layer,
            route,
            enabled,
            source,
            destination,
            amount,
            |message| {
                messages[len] = message;
                len += 1;
            },
        );
        send_messages(&mut state, &messages[..len]);
    }

    pub fn send_edit_layer(&self, layer: LayerId) {
        let mut state = self.port.lock();
        state.ext.selected_layer = layer;
        if let Some(patch) = state.ext.desired_patch.as_ref() {
            state.master_bpm = patch.layer(layer).bpm.clamp(30.0, 250.0);
        }
        send_selected_layer(&mut state);
    }

    pub fn send_layer_mode(&self, mode: LayerMode) {
        let mut state = self.port.lock();
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch.mode = mode;
        }
        let channel = state.channel();
        let mut messages = [[0_u8; 3]; 4];
        let mut len = 0;
        state.ext.encoder.layer_mode(channel, mode, |message| {
            messages[len] = message;
            len += 1;
        });
        send_messages(&mut state, &messages[..len]);
    }

    pub fn send_split_point(&self, split_point: u8) {
        let mut state = self.port.lock();
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch.set_split_point(split_point);
        }
        let channel = state.channel();
        let mut messages = [[0_u8; 3]; 4];
        let mut len = 0;
        state
            .ext
            .encoder
            .split_point(channel, split_point, |message| {
                messages[len] = message;
                len += 1;
            });
        send_messages(&mut state, &messages[..len]);
    }

    pub fn send_patch(&self, patch: &Patch) -> bool {
        let mut state = self.port.lock();
        sync_encoder_from_patch(&mut state, patch);
        state.ext.desired_patch = Some(patch.clone());
        state.ext.selected_layer = LayerId::A;
        resend_desired_patch(&mut state)
    }

    pub fn cache_patch(&self, patch: &Patch) {
        let mut state = self.port.lock();
        sync_encoder_from_patch(&mut state, patch);
        state.ext.desired_patch = Some(patch.clone());
        state.ext.selected_layer = LayerId::A;
    }

    pub fn cache_edit_layer(&self, layer: LayerId) {
        let mut state = self.port.lock();
        state.ext.selected_layer = layer;
        if let Some(patch) = state.ext.desired_patch.as_ref() {
            state.master_bpm = patch.layer(layer).bpm.clamp(30.0, 250.0);
        }
    }

    pub fn cache_layer_mode(&self, mode: LayerMode) {
        if let Some(patch) = self.port.lock().ext.desired_patch.as_mut() {
            patch.mode = mode;
        }
    }

    pub fn cache_split_point(&self, split_point: u8) {
        if let Some(patch) = self.port.lock().ext.desired_patch.as_mut() {
            patch.set_split_point(split_point);
        }
    }

    pub fn cache_param(&self, target: LayerTarget, param: ParamId, value: f32) {
        let mut state = self.port.lock();
        let Some(layer) = LayerId::from_target(target, state.ext.selected_layer) else {
            return;
        };
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch.layer_mut(layer).set_param(param, value);
        }
        if param == ParamId::Layer(LayerParam::Bpm) && layer == state.ext.selected_layer {
            state.master_bpm = value.clamp(30.0, 250.0);
        }
        let channel = state.channel();
        let _ = state
            .ext
            .encoder
            .param_for_layer(channel, layer, param, value, |_| {});
    }

    pub fn cache_modulation_param(
        &self,
        target: LayerTarget,
        route: ModRoute,
        parameter: ModulationParam,
    ) {
        let mut state = self.port.lock();
        let Some(layer) = LayerId::from_target(target, state.ext.selected_layer) else {
            return;
        };
        if let Some(patch) = state.ext.desired_patch.as_mut() {
            patch
                .layer_mut(layer)
                .set_modulation_param(route, parameter);
        }
    }
}

/// The Rev2's MIDI inputs: [`MidiInputPorts`] plus what every port's handler
/// needs to reach the engine.
pub struct MidiInputManager {
    ports: MidiInputPorts,
    control: SynthEngineControl,
    output: MidiOutputHandle,
}

impl MidiInputManager {
    pub fn new(control: SynthEngineControl, output: MidiOutputHandle) -> Self {
        Self {
            ports: MidiInputPorts::new(),
            control,
            output,
        }
    }

    pub fn sync(
        &mut self,
        entries: &[MidiInputEntry],
        clock_source: Option<&str>,
        clock_mode: MidiClockMode,
    ) {
        let (control, output) = (self.control.clone(), self.output.clone());
        let channel_changed = self
            .ports
            .sync(entries, clock_source, clock_mode, |context| {
                input_handler(context, control.clone(), output.clone())
            });
        if channel_changed {
            // Notes held on the old channel would never see their note off.
            self.control.all_notes_off();
        }
    }

    pub fn tick(&mut self) {
        let (control, output) = (self.control.clone(), self.output.clone());
        self.ports
            .tick(|context| input_handler(context, control.clone(), output.clone()));
    }

    pub fn connection_state(&self, port: &str) -> PortConnectionState {
        self.ports.connection_state(port)
    }

    pub fn refresh_available_ports(&mut self) {
        self.ports.refresh_available_ports();
    }
}

/// The closure that runs on a port's callback thread for every raw message.
fn input_handler(
    context: InputContext,
    control: SynthEngineControl,
    output: MidiOutputHandle,
) -> impl FnMut(u64, &[u8]) + Send + 'static {
    let mut decoder = rev2::ControllerDecoder::default();
    move |timestamp, message| {
        handle_message(
            &context.flags,
            timestamp,
            message,
            &context.port,
            &control,
            &mut decoder,
            &output,
            &context.clock_mode,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_message(
    flags: &MidiInputFlags,
    timestamp_micros: u64,
    message: &[u8],
    input_port: &str,
    control: &SynthEngineControl,
    decoder: &mut rev2::ControllerDecoder,
    output: &MidiOutputHandle,
    clock_mode: &SharedMidiClockMode,
) {
    if output.consume_echo_from(input_port, message) {
        return;
    }

    let is_clock_realtime = matches!(message, [0xf8] | [0xfa] | [0xfb] | [0xfc]);
    let event = match message {
        [0xf8] => Some(MidiRealtimeEvent::TimingClock { timestamp_micros }),
        [0xfa] => Some(MidiRealtimeEvent::Start),
        [0xfb] => Some(MidiRealtimeEvent::Continue),
        [0xfc] => Some(MidiRealtimeEvent::Stop),
        _ => None,
    };
    if is_clock_realtime {
        if !flags.clock() {
            return;
        }
        let mode = clock_mode.get();
        if flags.forward() && mode != MidiClockMode::Master {
            output.send_raw(message);
        }
        if mode.receives_clock()
            && let Some(event) = event
        {
            control.midi_realtime(event);
        }
        return;
    }

    if flags.forward() {
        output.send_raw(message);
    }

    if message.first() == Some(&0xf0) {
        if flags.patches() {
            handle_midi_sysex(message, control, decoder);
        }
        return;
    }

    if flags.control() && flags.accepts_channel(message) {
        handle_midi_control(message, control, decoder);
    }
}

/// Applies `update` to the cached sequence and returns what to tell the device.
/// A step or length edit can move the end of a sequence as the Rev2 stores it,
/// so it becomes every step whose Rev2 form changed.
fn apply_for_device(sequence: &mut LayerSequence, update: SequenceUpdate) -> Vec<SequenceUpdate> {
    let before = sequence.rev2_poly();
    let gated_before = sequence.rev2_gated();
    sequence.apply(update);
    if matches!(
        update,
        SequenceUpdate::GatedStep { .. } | SequenceUpdate::GatedLength(_)
    ) {
        let gated = sequence.rev2_gated();
        let mut changes = Vec::new();
        for (track, (old, new)) in gated_before.tracks.iter().zip(&gated.tracks).enumerate() {
            for (step, (old, new)) in old.steps.iter().zip(&new.steps).enumerate() {
                if old != new {
                    changes.push(SequenceUpdate::GatedStep {
                        track: track as u8,
                        step: step as u8,
                        value: *new,
                    });
                }
            }
        }
        return changes;
    }
    if !matches!(
        update,
        SequenceUpdate::PolyNote { .. }
            | SequenceUpdate::PolyVelocity { .. }
            | SequenceUpdate::PolyLaneStep { .. }
            | SequenceUpdate::PolyLength(_)
    ) {
        return vec![update];
    }
    let after = sequence.rev2_poly();
    let mut changes = Vec::new();
    for (step, (old, new)) in before.steps.iter().zip(&after.steps).enumerate() {
        for (lane, (old, new)) in old.lanes.iter().zip(&new.lanes).enumerate() {
            if old != new {
                changes.push(SequenceUpdate::PolyLaneStep {
                    step: step as u8,
                    lane: lane as u8,
                    value: *new,
                });
            }
        }
    }
    changes
}

fn resend_desired_patch(state: &mut OutputState) -> bool {
    if state.connection.is_none() {
        return false;
    }
    if let Some(patch) = state.ext.desired_patch.as_ref() {
        let mut message = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        let Ok(length) = rev2::encode::program_edit_buffer(patch, &mut message) else {
            return false;
        };
        if state
            .connection
            .as_mut()
            .is_none_or(|connection| connection.send(&message[..length]).is_err())
        {
            state.clear();
            return false;
        }
        state.ext.last_nrpn_values.clear();
        state.record_echo(&message[..length]);
    }
    send_selected_layer(state);
    state.connection.is_some()
}

fn send_messages(state: &mut OutputState, messages: &[[u8; 3]]) {
    let Some(connection) = state.connection.as_mut() else {
        return;
    };
    let mut sent = Vec::new();
    if !send_changed_nrpn_messages(&mut state.ext.last_nrpn_values, messages, |message| {
        if connection.send(message).is_ok() {
            sent.push(message.to_vec());
            true
        } else {
            false
        }
    }) {
        state.clear();
    } else {
        for message in sent {
            state.record_echo(&message);
        }
    }
}

fn send_controller_messages(state: &mut OutputState, messages: &[[u8; 3]]) {
    let Some(connection) = state.connection.as_mut() else {
        return;
    };
    let mut sent = Vec::new();
    for message in messages {
        if connection.send(message).is_err() {
            state.clear();
            return;
        }
        sent.push(message.to_vec());
    }
    for message in sent {
        state.record_echo(&message);
    }
}

fn send_selected_layer(state: &mut OutputState) {
    let channel = state.channel();
    let mut messages = [[0_u8; 3]; 4];
    let mut len = 0;
    state
        .ext
        .encoder
        .edit_layer(channel, state.ext.selected_layer, |message| {
            messages[len] = message;
            len += 1;
        });
    send_messages(state, &messages[..len]);
}

fn sync_encoder_from_patch(state: &mut OutputState, patch: &Patch) {
    let channel = state.channel();
    for layer in [LayerId::A, LayerId::B] {
        patch.layer(layer).for_each_param(|param, value| {
            let _ = state
                .ext
                .encoder
                .param_for_layer(channel, layer, param, value, |_| {});
        });
    }
}

fn send_output_clock_mode(state: &mut OutputState) -> bool {
    let channel = state.channel();
    let mut messages = [[0_u8; 3]; 4];
    let mut len = 0;
    state
        .ext
        .encoder
        .midi_clock_mode(channel, state.output_clock_mode, |message| {
            messages[len] = message;
            len += 1;
        });
    send_messages(state, &messages[..len]);
    state.connection.is_some()
}
fn handle_midi_sysex(
    message: &[u8],
    control: &SynthEngineControl,
    _decoder: &mut rev2::ControllerDecoder,
) {
    let mut remaining = message;
    while let Some(start) = remaining.iter().position(|byte| *byte == 0xf0) {
        remaining = &remaining[start..];
        let Some(end) = remaining.iter().position(|byte| *byte == 0xf7) else {
            eprintln!(
                "Incomplete SysEx frame received ({} bytes)",
                remaining.len()
            );
            return;
        };
        handle_midi_sysex_message(&remaining[..=end], control);
        remaining = &remaining[end + 1..];
    }
}

fn handle_midi_sysex_message(message: &[u8], control: &SynthEngineControl) {
    let Some(model) = message.get(2) else {
        eprintln!("Unsupported SysEx message");
        return;
    };
    let Some(command) = message.get(3) else {
        eprintln!("Unsupported SysEx message");
        return;
    };
    match (*model, *command) {
        (0x2f, 0x02) => match rev2::decode::program_data(message) {
            Ok(program) => {
                if !control.queue_midi_program(ProgramData::Rev2(program)) {
                    eprintln!("MIDI program import queue is full");
                }
            }
            Err(err) => eprintln!(
                "Invalid Rev2 Program Data message: {err:?} ({} bytes)",
                message.len()
            ),
        },
        (0x2f, 0x03) => match rev2::decode::program_edit_buffer(message) {
            Ok(program) => control.load_midi_edit_buffer(&program),
            Err(err) => eprintln!(
                "Invalid Rev2 Program Edit Buffer message: {err:?} ({} bytes)",
                message.len()
            ),
        },
        (0x2f, rev2::program::REQUEST_PROGRAM_COMMAND) => {
            respond_rev2_program_dump_request(message, control);
        }
        (0x2f, rev2::program::REQUEST_EDIT_BUFFER_COMMAND) => {
            respond_rev2_edit_buffer_dump_request(control);
        }
        (0x23, 0x02) => match p08::decode::program_data(message) {
            Ok(program) => {
                if !control.queue_midi_program(ProgramData::P08(program)) {
                    eprintln!("MIDI program import queue is full");
                }
            }
            Err(err) => eprintln!(
                "Invalid Prophet '08 Program Data message: {err:?} ({} bytes)",
                message.len()
            ),
        },
        (0x23, 0x03) => match p08::decode::program_edit_buffer(message) {
            Ok(patch) => control.load_midi_edit_buffer(&patch),
            Err(err) => eprintln!(
                "Invalid Prophet '08 Program Edit Buffer message: {err:?} ({} bytes)",
                message.len()
            ),
        },
        _ => eprintln!("Unsupported SysEx message"),
    }
}

fn respond_rev2_program_dump_request(message: &[u8], control: &SynthEngineControl) {
    if message.len() != rev2::REQUEST_PROGRAM_SYSEX_LEN {
        eprintln!(
            "Invalid Rev2 Request Program Dump message ({} bytes)",
            message.len()
        );
        return;
    }
    let bank = message[4];
    let program = message[5];
    let patch = (bank < 4)
        .then(|| patch_store::load_factory_slot(bank + 1, program.saturating_add(1)))
        .flatten()
        .or_else(|| control.midi_output().cached_patch())
        .unwrap_or_default();
    let mut response = [0_u8; rev2::PROGRAM_DATA_SYSEX_LEN];
    match rev2::encode::program_data(bank, program, &patch, &mut response) {
        Ok(length) => control.midi_output().send_raw(&response[..length]),
        Err(err) => eprintln!(
            "Failed to encode Rev2 Program Data response for bank {bank} program {program}: {err:?}"
        ),
    }
}

fn respond_rev2_edit_buffer_dump_request(control: &SynthEngineControl) {
    let patch = control.midi_output().cached_patch().unwrap_or_default();
    let mut response = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
    match rev2::encode::program_edit_buffer(&patch, &mut response) {
        Ok(length) => control.midi_output().send_raw(&response[..length]),
        Err(err) => eprintln!("Failed to encode Rev2 Program Edit Buffer response: {err:?}"),
    }
}

fn handle_midi_control(
    message: &[u8],
    control: &SynthEngineControl,
    decoder: &mut rev2::ControllerDecoder,
) {
    let msg = match MidiMessage::try_from(message) {
        Ok(msg) => msg,
        Err(err) => {
            eprintln!("Invalid MIDI message: {err}");
            return;
        }
    };

    match msg {
        MidiMessage::NoteOn(_, note, velocity) => {
            let note = u8::from(note);
            let velocity = u8::from(velocity);
            if velocity > 0 {
                control.midi_note_on(note, velocity as f32 / 127.0);
            } else {
                control.midi_note_off(note);
            }
        }
        MidiMessage::NoteOff(_, note, _) => control.midi_note_off(u8::from(note)),
        MidiMessage::PitchBendChange(_, bend) => {
            let value = u16::from(bend) as f32 / 16_383.0 * 2.0 - 1.0;
            control.pitch_bend(value);
        }
        MidiMessage::PolyphonicKeyPressure(_, _, pressure)
        | MidiMessage::ChannelPressure(_, pressure) => {
            control.pressure(u8::from(pressure) as f32 / 127.0);
        }
        MidiMessage::ControlChange(channel, controller, value) => {
            let controller = u8::from(controller);
            let value = u8::from(value);
            match controller {
                1 => control.mod_wheel(value as f32 / 127.0),
                64 => control.sustain_pedal(value >= 64),
                120 | 123 => control.all_notes_off(),
                _ if decoder.control_change(channel.index(), controller, value, |update| {
                    dispatch_inbound_update(control, update);
                }) => {}
                _ => control.control_change(controller, value as f32 / 127.0),
            }
        }
        _ => {}
    }
}

fn dispatch_inbound_update(control: &SynthEngineControl, update: rev2::MidiUpdate) {
    match update {
        rev2::MidiUpdate::Param {
            target,
            param,
            value,
        } => {
            control.set_midi_param(target, param, value);
        }
        rev2::MidiUpdate::Modulation {
            target,
            route,
            parameter,
        } => {
            control.set_midi_modulation_param(target, route, parameter);
        }
        rev2::MidiUpdate::MidiClockMode(mode) => control.set_midi_clock_mode(mode),
        rev2::MidiUpdate::MasterVolume(volume) => control.set_midi_master_volume(volume),
        rev2::MidiUpdate::LayerMode(mode) => control.set_midi_layer_mode(mode),
        rev2::MidiUpdate::SplitPoint(split_point) => control.set_midi_split_point(split_point),
        rev2::MidiUpdate::EditLayer(layer) => control.set_midi_edit_layer(layer),
        rev2::MidiUpdate::Sequence { target, update } => control.set_midi_sequence(target, update),
        rev2::MidiUpdate::SequencerRunning { target, running } => {
            control.set_midi_sequencer_running(target, running)
        }
        rev2::MidiUpdate::SequencerRecording { target, recording } => {
            control.set_midi_sequencer_recording(target, recording)
        }
    }
}

/// Sends only NRPN sequences whose quantized value differs from the last value
/// successfully sent on this connection.
fn send_changed_nrpn_messages(
    last_values: &mut HashMap<u16, u16>,
    messages: &[[u8; 3]],
    mut send: impl FnMut(&[u8; 3]) -> bool,
) -> bool {
    debug_assert_eq!(messages.len() % 4, 0);
    for sequence in messages.as_chunks::<4>().0 {
        debug_assert_eq!(sequence[0][1], 99);
        debug_assert_eq!(sequence[1][1], 98);
        debug_assert_eq!(sequence[2][1], 6);
        debug_assert_eq!(sequence[3][1], 38);

        let number = u16::from(sequence[0][2]) * 128 + u16::from(sequence[1][2]);
        let value = u16::from(sequence[2][2]) * 128 + usize::from(sequence[3][2]) as u16;
        if last_values.get(&number) == Some(&value) {
            continue;
        }
        if sequence.iter().any(|message| !send(message)) {
            return false;
        }
        last_values.insert(number, value);
    }
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::engine::{AudioCommand, MidiUiUpdate, create_synth_engine_bridge};
    use synth_prophet::rev2::{
        ControlMessage, EnvId, EnvParam, FilterParam, GlobalParam, LayerIndex, LayerTarget,
        PolyLaneStep, PolyNote, PolyVelocity, Rev2Message, SequenceUpdate,
    };

    #[test]
    fn gated_length_reaches_the_device_as_reset_steps() {
        let mut sequence = LayerSequence::default();
        for track in &mut sequence.gated.tracks {
            track.steps.fill(synth_prophet::rev2::GatedStep::Rest);
        }
        let step = |track, step, value| SequenceUpdate::GatedStep { track, step, value };

        let sent = apply_for_device(&mut sequence, SequenceUpdate::GatedLength(8));
        let resets =
            [0, 1, 2, 3].map(|track| step(track, 8, synth_prophet::rev2::GatedStep::Reset));
        assert_eq!(sent, resets);

        let value = synth_prophet::rev2::GatedStep::Value(5);
        assert!(apply_for_device(&mut sequence, step(0, 8, value)).is_empty());
        let sent = apply_for_device(&mut sequence, SequenceUpdate::GatedLength(16));
        assert_eq!(sent[0], step(0, 8, value));
        assert_eq!(sent.len(), 4);
    }

    #[test]
    fn live_edits_keep_the_device_sequence_ending_at_the_length() {
        let rest = PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Rest,
        };
        let note = PolyLaneStep {
            note: PolyNote::Note(64),
            velocity: PolyVelocity::Velocity(100),
        };
        let mut sequence = LayerSequence {
            poly_length: 3,
            ..LayerSequence::default()
        };
        sequence.poly.steps[3].lanes[0] = note;
        let changed = |step, lane, value| SequenceUpdate::PolyLaneStep { step, lane, value };

        // The first note: the empty steps around it become rests and step 4,
        // past the length, is sent empty.
        let sent = apply_for_device(&mut sequence, changed(1, 0, note));
        let end = PolyLaneStep {
            velocity: PolyVelocity::Reset,
            ..note
        };
        assert_eq!(
            sent,
            [
                changed(0, 0, rest),
                changed(1, 0, note),
                changed(2, 0, rest),
                changed(3, 0, end)
            ]
        );

        // A longer sequence brings step 4 back and ends one step later.
        let sent = apply_for_device(&mut sequence, SequenceUpdate::PolyLength(4));
        assert_eq!(sent, [changed(3, 0, note)]);

        // A cleared step inside the length goes out as a rest.
        let sent = apply_for_device(&mut sequence, changed(1, 0, PolyLaneStep::default()));
        assert_eq!(sent, [changed(1, 0, rest)]);
    }

    fn handle_midi(
        message: &[u8],
        control: &SynthEngineControl,
        decoder: &mut rev2::ControllerDecoder,
    ) {
        if message.first() == Some(&0xf0) {
            handle_midi_sysex(message, control, decoder);
            return;
        }
        handle_midi_control(message, control, decoder);
    }

    fn stored_program_message(bank: u8, program: u8) -> [u8; rev2::PROGRAM_DATA_SYSEX_LEN] {
        let mut edit = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        rev2::encode::program_edit_buffer(&Patch::default(), &mut edit).unwrap();
        let mut message = [0_u8; rev2::PROGRAM_DATA_SYSEX_LEN];
        message[..6].copy_from_slice(&[0xf0, 0x01, 0x2f, 0x02, bank, program]);
        let payload_end = message.len() - 1;
        message[6..payload_end].copy_from_slice(&edit[4..edit.len() - 1]);
        message[payload_end] = 0xf7;
        message
    }

    fn p08_stored_program_message(bank: u8, program: u8) -> [u8; p08::PROGRAM_DATA_SYSEX_LEN] {
        // An all-zero packed payload is a valid default Prophet '08 program.
        let mut message = [0_u8; p08::PROGRAM_DATA_SYSEX_LEN];
        message[..6].copy_from_slice(&[0xf0, 0x01, 0x23, 0x02, bank, program]);
        message[p08::PROGRAM_DATA_SYSEX_LEN - 1] = 0xf7;
        message
    }

    fn all_flags() -> Arc<MidiInputFlags> {
        MidiInputFlags::from_entry(&MidiInputEntry::new("test input"), false)
    }

    fn shared_clock_mode(mode: MidiClockMode) -> SharedMidiClockMode {
        SharedMidiClockMode::new(mode)
    }

    #[test]
    fn inbound_nrpn_fans_out_to_engine_and_ui_without_output_path() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut decoder = rev2::ControllerDecoder::default();
        for (controller, value) in [(99, 0), (98, 20), (6, 1), (38, 126)] {
            assert!(decoder.control_change(0, controller, value, |update| {
                dispatch_inbound_update(&bridge.control, update);
            }));
        }
        assert!(
            matches!(audio.control.0.pop(), Ok(AudioCommand::Control(message)) if message == ControlMessage::SetParam { target: LayerTarget::Explicit(LayerId::A.into()), param: ParamId::Env(EnvId::Filter, EnvParam::Amount).into(), value: 1.0 }.into())
        );
        let mut ui_update = None;
        bridge
            .view
            .drain_midi_ui_updates(|update| ui_update = Some(update));
        assert!(matches!(
            ui_update,
            Some(MidiUiUpdate::Param {
                target: LayerTarget::Explicit(LayerIndex(0)),
                param: ParamId::Env(EnvId::Filter, EnvParam::Amount),
                value: 1.0,
            })
        ));
    }

    #[test]
    fn inbound_layer_mode_and_split_update_engine_and_ui_without_echo() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let output = bridge.control.midi_output();
        output.cache_patch(&Patch::default());

        dispatch_inbound_update(
            &bridge.control,
            rev2::MidiUpdate::LayerMode(LayerMode::Split),
        );
        dispatch_inbound_update(&bridge.control, rev2::MidiUpdate::SplitPoint(72));

        assert!(
            matches!(audio.control.0.pop(), Ok(AudioCommand::Control(message)) if message == GlobalParam::LayerMode(
                LayerMode::Split
            ).into())
        );
        assert!(
            matches!(audio.control.0.pop(), Ok(AudioCommand::Control(message)) if message == GlobalParam::SplitPoint(72).into())
        );

        let mut updates = Vec::new();
        bridge
            .view
            .drain_midi_ui_updates(|update| updates.push(update));
        assert!(
            updates
                .iter()
                .any(|update| matches!(update, MidiUiUpdate::LayerMode(LayerMode::Split)))
        );
        assert!(
            updates
                .iter()
                .any(|update| matches!(update, MidiUiUpdate::SplitPoint(72)))
        );

        let state = output.lock();
        let cached = state.ext.desired_patch.as_ref().unwrap();
        assert_eq!(cached.mode, LayerMode::Split);
        assert_eq!(cached.split_point, 72);
        assert!(state.ext.last_nrpn_values.is_empty());
    }

    #[test]
    fn inbound_layer_targets_are_preserved_for_the_dual_layer_engine() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        for target in [LayerTarget::Edit, LayerTarget::Explicit(LayerId::A.into())] {
            dispatch_inbound_update(
                &bridge.control,
                rev2::MidiUpdate::Param {
                    target,
                    param: ParamId::Filter(FilterParam::Resonance),
                    value: 0.5,
                },
            );
            assert!(matches!(
                audio.control.0.pop(),
                Ok(AudioCommand::Control(message)) if message == ControlMessage::SetParam { target, param: ParamId::Filter(FilterParam::Resonance).into(), value: 0.5 }.into()
            ));
        }

        dispatch_inbound_update(
            &bridge.control,
            rev2::MidiUpdate::Param {
                target: LayerTarget::Explicit(LayerId::B.into()),
                param: ParamId::Filter(FilterParam::Resonance),
                value: 1.0,
            },
        );
        assert!(
            matches!(audio.control.0.pop(), Ok(AudioCommand::Control(message)) if message == ControlMessage::SetParam { target: LayerTarget::Explicit(LayerId::B.into()), param: ParamId::Filter(FilterParam::Resonance).into(), value: 1.0 }.into())
        );
    }

    #[test]
    fn output_handle_starts_disconnected() {
        let output = MidiOutputHandle::default();
        assert!(!output.is_connected());
        assert!(!output.send_patch(&Patch::default()));
    }

    #[test]
    fn disconnected_output_retains_patch_edits_and_clock_mode() {
        let output = MidiOutputHandle::default();
        assert!(!output.send_patch(&Patch::default()));

        output.send_param(LayerId::A, ParamId::Layer(LayerParam::Bpm), 137.0);
        assert!(output.set_output_clock_mode(MidiClockMode::SlaveNoStartStop));

        let state = output.lock();
        assert_eq!(state.ext.desired_patch.as_ref().unwrap().layer_a.bpm, 137.0);
        assert_eq!(state.output_clock_mode, MidiClockMode::SlaveNoStartStop);
    }

    #[test]
    fn changing_the_output_channel_forgets_what_the_device_was_told() {
        let output = MidiOutputHandle::default();
        output.lock().ext.last_nrpn_values.insert(163, 1);

        output.set_channel(0);
        assert_eq!(output.lock().ext.last_nrpn_values.len(), 1);

        output.set_channel(4);
        let state = output.lock();
        assert_eq!(state.channel(), 4);
        assert!(state.ext.last_nrpn_values.is_empty());
    }

    #[test]
    fn output_channel_is_used_for_encoded_messages() {
        let mut encoder = rev2::ControllerEncoder::default();
        let mut status = Vec::new();
        encoder.master_volume(5, 0.5, |message| status.push(message[0]));
        assert_eq!(status, vec![0xb5]);
    }

    #[test]
    fn midi_output_suppresses_repeated_quantized_nrpn_values() {
        let mut cache = HashMap::new();
        let messages = [[0xb0, 99, 0], [0xb0, 98, 33], [0xb0, 6, 0], [0xb0, 38, 13]];
        let mut sent = 0;

        assert!(send_changed_nrpn_messages(&mut cache, &messages, |_| {
            sent += 1;
            true
        }));
        assert!(send_changed_nrpn_messages(&mut cache, &messages, |_| {
            sent += 1;
            true
        }));
        assert_eq!(sent, 4);
    }

    #[test]
    fn midi_output_resends_after_cache_reset() {
        let mut cache = HashMap::new();
        let messages = [[0xb0, 99, 0], [0xb0, 98, 33], [0xb0, 6, 0], [0xb0, 38, 13]];
        let mut sent = 0;

        assert!(send_changed_nrpn_messages(&mut cache, &messages, |_| {
            sent += 1;
            true
        }));
        cache.clear();
        assert!(send_changed_nrpn_messages(&mut cache, &messages, |_| {
            sent += 1;
            true
        }));
        assert_eq!(sent, 8);
    }

    #[test]
    fn midi_output_cache_accepts_program_and_global_nrpn_numbers() {
        let mut cache = HashMap::new();
        let mut sent = 0;
        for messages in [
            [[0xb0, 99, 1], [0xb0, 98, 51], [0xb0, 6, 0], [0xb0, 38, 120]],
            [[0xb0, 99, 32], [0xb0, 98, 3], [0xb0, 6, 0], [0xb0, 38, 2]],
        ] {
            assert!(send_changed_nrpn_messages(&mut cache, &messages, |_| {
                sent += 1;
                true
            }));
        }
        assert_eq!(sent, 8);
        assert_eq!(cache.get(&179), Some(&120));
        assert_eq!(cache.get(&4099), Some(&2));
    }

    #[test]
    fn output_cache_tracks_both_layers_topology_and_selected_tempo() {
        let output = MidiOutputHandle::default();
        let mut patch = Patch::default();
        patch.layer_a.bpm = 90.0;
        patch.layer_b.bpm = 150.0;
        output.cache_patch(&patch);
        output.cache_edit_layer(LayerId::B);
        output.cache_layer_mode(LayerMode::Split);
        output.cache_split_point(72);
        output.cache_param(
            LayerTarget::Explicit(LayerId::A.into()),
            ParamId::Filter(FilterParam::Resonance),
            0.25,
        );
        output.send_param(LayerId::B, ParamId::Amp(AmpParam::PanModMode), 1.0);

        let state = output.lock();
        let cached = state.ext.desired_patch.as_ref().unwrap();
        assert_eq!(state.ext.selected_layer, LayerId::B);
        assert_eq!(state.master_bpm, 150.0);
        assert_eq!(cached.mode, LayerMode::Split);
        assert_eq!(cached.split_point, 72);
        assert_eq!(cached.layer_a.filter.resonance, 0.25);
        assert_eq!(
            cached.layer_b.amplifier.pan_mod_mode,
            synth_prophet::rev2::PanModMode::Fixed
        );
    }

    #[test]
    fn ui_topology_and_sequencer_sends_update_the_output_cache() {
        let output = MidiOutputHandle::default();
        output.cache_patch(&Patch::default());

        output.send_layer_mode(LayerMode::Stack);
        output.send_split_point(72);
        output.send_edit_layer(LayerId::B);
        output.send_sequencer_running(LayerId::B, true);
        output.send_sequencer_recording(LayerId::B, true);
        output.send_sequence(
            LayerId::B,
            SequenceUpdate::Type(synth_prophet::rev2::SequencerType::Gated),
        );

        let state = output.lock();
        let cached = state.ext.desired_patch.as_ref().unwrap();
        assert_eq!(cached.mode, LayerMode::Stack);
        assert_eq!(cached.split_point, 72);
        assert_eq!(state.ext.selected_layer, LayerId::B);
        assert_eq!(
            cached.layer_b.sequence.sequencer_type,
            synth_prophet::rev2::SequencerType::Gated
        );
    }

    #[test]
    fn selected_clock_is_consumed_only_in_slave_mode() {
        for (mode, expected) in [
            (MidiClockMode::Off, false),
            (MidiClockMode::Slave, true),
            (MidiClockMode::Master, false),
        ] {
            let (mut audio, bridge) = create_synth_engine_bridge(16);
            let output = MidiOutputHandle::default();
            let flags = MidiInputFlags::from_entry(&MidiInputEntry::new("test input"), true);
            let mut decoder = rev2::ControllerDecoder::default();
            handle_message(
                flags.as_ref(),
                42,
                &[0xf8],
                "clock source",
                &bridge.control,
                &mut decoder,
                &output,
                &shared_clock_mode(mode),
            );
            assert_eq!(audio.control.0.pop().is_ok(), expected, "mode={mode:?}");
        }
    }

    #[test]
    fn output_echo_cache_does_not_swallow_note_off_from_another_input_port() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let output = MidiOutputHandle::default();
        {
            let mut state = output.lock();
            state.configured_port = Some("Noctum USB MIDI (development)".to_owned());
            // These model identical NoteOff messages forwarded during the
            // immediately preceding chord, still inside the echo TTL.
            state.record_echo(&[0x80, 64, 0]);
            state.record_echo(&[0x80, 62, 0]);
        }
        let mut decoder = rev2::ControllerDecoder::default();
        let flags = all_flags();

        for message in [[0x80, 64, 0], [0x80, 62, 0]] {
            handle_message(
                flags.as_ref(),
                0,
                &message,
                "Arturia MiniLab mkII",
                &bridge.control,
                &mut decoder,
                &output,
                &shared_clock_mode(MidiClockMode::Off),
            );
        }

        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(Rev2Message::Control(
                ControlMessage::NoteOff { note: 64 }
            )))
        ));
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(Rev2Message::Control(
                ControlMessage::NoteOff { note: 62 }
            )))
        ));
        assert_eq!(output.lock().recent_messages.len(), 2);
    }

    #[test]
    fn echoed_patch_is_not_applied_to_ui() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        let output = MidiOutputHandle::default();
        let mut message = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        rev2::encode::program_edit_buffer(&Patch::default(), &mut message).unwrap();
        {
            let mut state = output.lock();
            state.configured_port = Some("loopback".to_owned());
            state.record_echo(&message);
        }
        let mut decoder = rev2::ControllerDecoder::default();

        handle_message(
            all_flags().as_ref(),
            0,
            &message,
            "loopback",
            &bridge.control,
            &mut decoder,
            &output,
            &shared_clock_mode(MidiClockMode::Off),
        );

        let mut updates = 0;
        bridge.view.drain_midi_ui_updates(|_| updates += 1);
        assert_eq!(updates, 0);
    }

    #[test]
    fn inbound_edit_buffer_updates_engine_and_ui_path() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut program = Patch {
            mode: synth_prophet::rev2::LayerMode::Stack,
            ..Default::default()
        };
        program.layer_a.filter.resonance = 1.0;
        program.layer_b.filter.resonance = 0.5;
        program.layer_a.sequence.sequencer_type = synth_prophet::rev2::SequencerType::Polyphonic;
        program.layer_a.sequence.gated.tracks[0].steps[0] =
            synth_prophet::rev2::GatedStep::Value(125);
        program.layer_a.sequence.poly.steps[0].lanes[0].note = synth_prophet::rev2::PolyNote::Tie;
        program.layer_a.sequence.poly.steps[0].lanes[0].velocity =
            synth_prophet::rev2::PolyVelocity::Velocity(127);
        let mut message = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        rev2::encode::program_edit_buffer(&program, &mut message).unwrap();
        let mut decoder = rev2::ControllerDecoder::default();
        handle_midi(&message, &bridge.control, &mut decoder);

        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Program(patch))
                if patch.mode == synth_prophet::rev2::LayerMode::Stack
                    && (patch.layer_b.filter.resonance - 0.5).abs() < 0.01
                    && patch.layer_a.sequence.poly.steps[0].lanes[0].note
                        == synth_prophet::rev2::PolyNote::Tie
        ));
        let mut ui_program = None;
        bridge.view.drain_midi_ui_updates(|update| {
            if let MidiUiUpdate::Program(program) = update {
                ui_program = Some(program);
            }
        });
        let ui_program = ui_program.expect("program UI update");
        assert_eq!(
            ui_program.layer_a.sequence.gated.tracks[0].steps[0],
            synth_prophet::rev2::GatedStep::Value(125)
        );
        assert_eq!(
            ui_program.layer_a.sequence.poly.steps[0].lanes[0].velocity,
            synth_prophet::rev2::PolyVelocity::Velocity(127)
        );
        assert_eq!(ui_program.mode, synth_prophet::rev2::LayerMode::Stack);
        assert!((ui_program.layer_a.filter.resonance - 1.0).abs() < 0.01);
        assert!((ui_program.layer_b.filter.resonance - 0.5).abs() < 0.01);
    }

    #[test]
    fn inbound_stored_program_is_queued_without_changing_current_patch() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let message = stored_program_message(4, 0);
        let mut decoder = rev2::ControllerDecoder::default();
        handle_midi(&message, &bridge.control, &mut decoder);

        let mut imported = None;
        bridge
            .view
            .drain_midi_program_imports(|program| imported = Some(program));
        let imported = imported.unwrap();
        assert_eq!((imported.bank(), imported.program()), (4, 0));
        let mut ui_updates = 0;
        bridge.view.drain_midi_ui_updates(|_| ui_updates += 1);
        assert_eq!(ui_updates, 0);
        assert!(audio.control.0.pop().is_err());
    }

    #[test]
    fn inbound_p08_stored_program_is_queued_without_changing_current_patch() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let message = p08_stored_program_message(1, 99);
        let mut decoder = rev2::ControllerDecoder::default();
        handle_midi(&message, &bridge.control, &mut decoder);

        let mut imported = None;
        bridge
            .view
            .drain_midi_program_imports(|program| imported = Some(program));
        let imported = imported.unwrap();
        assert!(matches!(&imported, ProgramData::P08(_)));
        assert_eq!((imported.bank(), imported.program()), (1, 99));
        let mut ui_updates = 0;
        bridge.view.drain_midi_ui_updates(|_| ui_updates += 1);
        assert_eq!(ui_updates, 0);
        assert!(audio.control.0.pop().is_err());
    }

    #[test]
    fn splits_batched_program_sysex_frames() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let first = stored_program_message(4, 0);
        let second = stored_program_message(4, 1);
        let mut batch = Vec::with_capacity(first.len() + second.len());
        batch.extend_from_slice(&first);
        batch.extend_from_slice(&second);
        let mut decoder = rev2::ControllerDecoder::default();
        handle_midi(&batch, &bridge.control, &mut decoder);

        let mut locations = Vec::new();
        bridge.view.drain_midi_program_imports(|program| {
            locations.push((program.bank(), program.program()))
        });
        assert_eq!(locations, [(4, 0), (4, 1)]);
        let mut ui_updates = 0;
        bridge.view.drain_midi_ui_updates(|_| ui_updates += 1);
        assert_eq!(ui_updates, 0);
        assert!(audio.control.0.pop().is_err());
    }

    #[test]
    fn control_flag_gates_note_messages() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut decoder = rev2::ControllerDecoder::default();
        let mut entry = MidiInputEntry::new("test input");
        entry.control = false;
        let flags = MidiInputFlags::from_entry(&entry, false);
        handle_message(
            flags.as_ref(),
            0,
            &[0x90, 60, 100],
            "test input",
            &bridge.control,
            &mut decoder,
            &MidiOutputHandle::default(),
            &shared_clock_mode(MidiClockMode::Off),
        );
        assert!(audio.control.0.pop().is_err());
    }

    #[test]
    fn selected_clock_source_routes_realtime_with_midir_timestamp() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut decoder = rev2::ControllerDecoder::default();
        let flags = {
            let mut entry = MidiInputEntry::new("test input");
            entry.control = false;
            entry.patches = false;
            entry.forward = false;
            MidiInputFlags::from_entry(&entry, true)
        };
        let clock = shared_clock_mode(MidiClockMode::Slave);
        handle_message(
            flags.as_ref(),
            123_456,
            &[0xf8],
            "test input",
            &bridge.control,
            &mut decoder,
            &MidiOutputHandle::default(),
            &clock,
        );
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(Rev2Message::Control(
                ControlMessage::MidiRealtime(MidiRealtimeEvent::TimingClock {
                    timestamp_micros: 123_456
                })
            )))
        ));

        handle_message(
            flags.as_ref(),
            0,
            &[0xfb],
            "test input",
            &bridge.control,
            &mut decoder,
            &MidiOutputHandle::default(),
            &clock,
        );
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(Rev2Message::Control(
                ControlMessage::MidiRealtime(MidiRealtimeEvent::Continue)
            )))
        ));
    }

    #[test]
    fn patches_flag_gates_sysex_messages() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        let mut decoder = rev2::ControllerDecoder::default();
        let flags = {
            let mut entry = MidiInputEntry::new("test input");
            entry.control = true;
            entry.patches = false;
            entry.forward = false;
            MidiInputFlags::from_entry(&entry, false)
        };
        let message = stored_program_message(4, 0);
        handle_message(
            flags.as_ref(),
            0,
            &message,
            "test input",
            &bridge.control,
            &mut decoder,
            &MidiOutputHandle::default(),
            &shared_clock_mode(MidiClockMode::Off),
        );

        let mut imported = None;
        bridge
            .view
            .drain_midi_program_imports(|program| imported = Some(program));
        assert!(imported.is_none());
    }

    fn flags_on_channel(channel: Option<u8>) -> Arc<MidiInputFlags> {
        let mut entry = MidiInputEntry::new("test input");
        entry.channel = channel;
        MidiInputFlags::from_entry(&entry, false)
    }

    fn pops_control_event(flags: &MidiInputFlags, message: &[u8]) -> bool {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut decoder = rev2::ControllerDecoder::default();
        handle_message(
            flags,
            0,
            message,
            "test input",
            &bridge.control,
            &mut decoder,
            &MidiOutputHandle::default(),
            &shared_clock_mode(MidiClockMode::Off),
        );
        audio.control.0.pop().is_ok()
    }

    #[test]
    fn all_channels_accepts_every_channel() {
        let flags = flags_on_channel(None);
        for channel in 0..16u8 {
            assert!(pops_control_event(&flags, &[0x90 | channel, 60, 100]));
        }
    }

    #[test]
    fn selected_channel_ignores_the_others() {
        let flags = flags_on_channel(Some(2));
        assert!(pops_control_event(&flags, &[0x92, 60, 100]));
        assert!(!pops_control_event(&flags, &[0x90, 60, 100]));
        assert!(!pops_control_event(&flags, &[0x93, 60, 100]));
        // Every kind of channel message is filtered, not only notes.
        assert!(pops_control_event(&flags, &[0xe2, 0, 64]));
        assert!(!pops_control_event(&flags, &[0xe0, 0, 64]));
        assert!(pops_control_event(&flags, &[0xb2, 1, 64]));
        assert!(!pops_control_event(&flags, &[0xb0, 1, 64]));
        assert!(pops_control_event(&flags, &[0xd2, 90]));
        assert!(!pops_control_event(&flags, &[0xd0, 90]));
    }

    #[test]
    fn all_flags_process_control_and_sysex() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut decoder = rev2::ControllerDecoder::default();
        let output = MidiOutputHandle::default();
        handle_message(
            all_flags().as_ref(),
            0,
            &[0x90, 60, 100],
            "test input",
            &bridge.control,
            &mut decoder,
            &output,
            &shared_clock_mode(MidiClockMode::Off),
        );
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(Rev2Message::Control(
                ControlMessage::NoteOn { note: 60, .. }
            )))
        ));
    }
}
