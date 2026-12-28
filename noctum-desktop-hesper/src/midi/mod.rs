//! Hesper MIDI: what the bytes on the ports mean.
//!
//! `noctum_desktop_core::midi` opens, lists and reconnects the ports and knows nothing about the
//! instrument. This module supplies what takes the messages of an input port
//! ([`MidiReceiver`]: NRPN, CC, SysEx and clock decoding into engine control
//! messages) and the outbound state for the Rev2 (NRPN encoding and the cached
//! patch).

mod program_change;

use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, mpsc::Sender},
};
use wmidi::MidiMessage;

use noctum_core::{
    ClockDivision,
    midi::{
        MidiChannel,
        clock::{MidiClockMode, MidiRealtimeEvent},
    },
    sequencer::{BankEdit, PatternBank},
};
use noctum_desktop_core::{
    library::LibraryPath,
    midi::{
        InputReceiver, MidiOutputHandle as PortOutput, MidiOutputState,
        route::{Listening, PartChannels},
    },
};
use noctum_hesper::{
    instrument::{
        AmpParam, ControlMessage, LayerId, LayerMode, LayerParam, LayerPatch, LayerSequence,
        LayerTarget, ModDestination, ModRoute, ModSource, ModulationParam, ParamId, Patch, Program,
        ProgramSequences, SequenceUpdate, SequencerType, StoredProgram, midi as rev2,
        sequencer::convert::{pattern_of, replace_sequence, rev2_sequence, write_pattern},
    },
    program::ProgramData,
    prophet_08::midi as p08,
};

use crate::{
    engine::SynthEngineControl,
    midi::program_change::{ProgramInput, start_loader},
    patch_store,
};

/// Hesper's side of the MIDI output: how values are encoded and what the
/// device was last told.
pub struct HesperOutput {
    encoder: rev2::ControllerEncoder,
    last_nrpn_values: HashMap<u16, u16>,
    desired_program: Option<Program>,
    /// What the device plays of the program's patterns, in the form it stores.
    sequences: ProgramSequences,
    selected_layer: LayerId,
}

impl HesperOutput {
    /// What the device has to change for its sequences to be the layer's
    /// patterns, and takes it as done.
    fn take_sequence_updates(&mut self, layer: LayerId) -> Vec<SequenceUpdate> {
        let Some(program) = self.desired_program.as_ref() else {
            return Vec::new();
        };
        let division = program.layer(layer).clock_divide;
        let (sequence, misfit) = rev2_sequence(program.patterns.layer(layer), division);
        if misfit.is_some() {
            return Vec::new();
        }
        let sequence = device_sequence(&sequence);
        let updates = sequence_updates(self.sequences.layer(layer), &sequence);
        *self.sequences.layer_mut(layer) = sequence;
        updates
    }
}

type OutputState = MidiOutputState<HesperOutput>;

/// MIDI output connection shared by every UI-facing control handle.
#[derive(Clone)]
pub struct MidiOutputHandle {
    port: PortOutput<HesperOutput>,
}

impl Default for MidiOutputHandle {
    fn default() -> Self {
        Self {
            port: PortOutput::new(
                HesperOutput {
                    encoder: rev2::ControllerEncoder::default(),
                    last_nrpn_values: HashMap::new(),
                    desired_program: None,
                    sequences: ProgramSequences::default(),
                    selected_layer: LayerId::A,
                },
                bring_device_up_to_date,
            ),
        }
    }
}

impl std::ops::Deref for MidiOutputHandle {
    type Target = PortOutput<HesperOutput>;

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
    resend_desired_program(state)
}

/// Where in the library a received program is stored.
pub(crate) fn midi_program_import_path(program: &ProgramData) -> Option<LibraryPath> {
    let title = match program {
        ProgramData::Rev2(program) => program.stored.layer_a.name.as_str(),
        ProgramData::P08(program) => program.stored.layer_a.name.as_str(),
    };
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

    /// The program as a Rev2 stores it.
    pub fn cached_program(&self) -> Option<StoredProgram> {
        let state = self.port.lock();
        let program = state.ext.desired_program.as_ref()?;
        Some(program.to_stored().0)
    }

    pub fn send_param(&self, layer: LayerId, param: ParamId, value: f32) {
        let mut state = self.port.lock();
        if let Some(program) = state.ext.desired_program.as_mut() {
            program.layer_mut(layer).set_param(param, value);
        }
        if param == ParamId::Amp(AmpParam::PanModMode) {
            state.ext.selected_layer = layer;
            // CC 10 is edit-targeted on Hesper, so explicitly select the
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
        if param == ParamId::Layer(LayerParam::ClockDivide) {
            // Patterns may fit now that did not before.
            send_sequences(&mut state, layer);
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

    /// Follows a change of a layer's patterns.
    pub fn send_pattern_edit(&self, layer: LayerId, edit: BankEdit) {
        let mut state = self.port.lock();
        if let Some(program) = state.ext.desired_program.as_mut() {
            program.patterns.layer_mut(layer).apply(edit);
            send_sequences(&mut state, layer);
        }
    }

    /// Records a sequencer change that the device already has. Returns what it
    /// changes in the patterns of the layer.
    pub fn receive_sequence(
        &self,
        target: LayerTarget,
        update: SequenceUpdate,
    ) -> Option<(LayerId, Vec<BankEdit>)> {
        let mut state = self.port.lock();
        let ext = &mut state.ext;
        let layer = LayerId::from_target(target, ext.selected_layer)?;
        let program = ext.desired_program.as_mut()?;
        let division = program.layer(layer).clock_divide;
        let sequence = ext.sequences.layer_mut(layer);
        sequence.apply(update);
        // A Rev2 stores no lengths.
        sequence.gated_length = sequence.gated.implied_length();
        sequence.poly_length = sequence.poly.implied_length();
        let bank = program.patterns.layer_mut(layer);
        let edits = edits_of(bank, |bank| match update {
            SequenceUpdate::Type(kind) => select_kind(bank, kind, division),
            SequenceUpdate::GatedMode(_)
            | SequenceUpdate::GatedDestination { .. }
            | SequenceUpdate::GatedStep { .. } => {
                replace_sequence(sequence, SequencerType::Gated, division, bank);
            }
            SequenceUpdate::PolyNote { .. }
            | SequenceUpdate::PolyVelocity { .. }
            | SequenceUpdate::PolyLaneStep { .. } => {
                replace_sequence(sequence, SequencerType::Polyphonic, division, bank);
            }
        });
        Some((layer, edits))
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
        if let Some(program) = state.ext.desired_program.as_mut() {
            program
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
        if let Some(program) = state.ext.desired_program.as_ref() {
            state.master_bpm = program.layer(layer).bpm.clamp(30.0, 250.0);
        }
        send_selected_layer(&mut state);
    }

    pub fn send_layer_mode(&self, mode: LayerMode) {
        let mut state = self.port.lock();
        if let Some(program) = state.ext.desired_program.as_mut() {
            program.mode = mode;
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
        if let Some(program) = state.ext.desired_program.as_mut() {
            program.set_split_point(split_point);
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

    /// The program the device has, or gets when it connects.
    #[cfg(test)]
    pub fn last_program(&self) -> Option<Program> {
        self.port.lock().ext.desired_program.clone()
    }

    pub fn send_program(&self, program: &Program) -> bool {
        let mut state = self.port.lock();
        sync_encoder_from_patch(&mut state, program);
        state.ext.sequences = device_sequences(&program.to_stored().0.sequences);
        state.ext.desired_program = Some(program.clone());
        state.ext.selected_layer = LayerId::A;
        resend_desired_program(&mut state)
    }

    /// The next connection does not send the program of this one.
    pub fn forget_program(&self) {
        self.port.lock().ext.desired_program = None;
    }

    /// Records a program that the device already has, with these sequences.
    pub fn cache_program(&self, program: &Program, sequences: ProgramSequences) {
        let mut state = self.port.lock();
        sync_encoder_from_patch(&mut state, program);
        // The values sent before are not the device's any more.
        state.ext.last_nrpn_values.clear();
        state.ext.sequences = device_sequences(&sequences);
        state.ext.desired_program = Some(program.clone());
        state.ext.selected_layer = LayerId::A;
    }

    /// Records that the device already has layer A of `program` in `layer`.
    pub fn cache_layer_program(&self, layer: LayerId, program: &Program) {
        let mut state = self.port.lock();
        let Some(cached) = state.ext.desired_program.as_mut() else {
            return;
        };
        cached.layer_mut(layer).clone_from(&program.layer_a);
        cached
            .patterns
            .layer_mut(layer)
            .clone_from(&program.patterns.layer_a);
        sync_encoder_layer(&mut state, layer, &program.layer_a);
        state.ext.last_nrpn_values.clear();
        *state.ext.sequences.layer_mut(layer) =
            device_sequence(&program.to_stored().0.sequences.layer_a);
        if layer == state.ext.selected_layer {
            state.master_bpm = program.layer_a.bpm.clamp(30.0, 250.0);
        }
    }

    pub fn cache_edit_layer(&self, layer: LayerId) {
        let mut state = self.port.lock();
        state.ext.selected_layer = layer;
        if let Some(program) = state.ext.desired_program.as_ref() {
            state.master_bpm = program.layer(layer).bpm.clamp(30.0, 250.0);
        }
    }

    pub fn cache_layer_mode(&self, mode: LayerMode) {
        if let Some(program) = self.port.lock().ext.desired_program.as_mut() {
            program.mode = mode;
        }
    }

    pub fn cache_split_point(&self, split_point: u8) {
        if let Some(program) = self.port.lock().ext.desired_program.as_mut() {
            program.set_split_point(split_point);
        }
    }

    /// Records a parameter change that the device already has. Returns what it
    /// changes in the patterns of the layer, if anything: on a Rev2 the clock
    /// divide is the rate of the sequences.
    pub fn receive_param(
        &self,
        target: LayerTarget,
        param: ParamId,
        value: f32,
    ) -> Option<(LayerId, Vec<BankEdit>)> {
        let mut state = self.port.lock();
        let ext = &mut state.ext;
        let layer = LayerId::from_target(target, ext.selected_layer)?;
        let mut edits = Vec::new();
        if let Some(program) = ext.desired_program.as_mut() {
            let before = program.layer(layer).clock_divide;
            program.layer_mut(layer).set_param(param, value);
            let division = program.layer(layer).clock_divide;
            if division != before {
                let sequence = ext.sequences.layer(layer);
                edits = edits_of(program.patterns.layer_mut(layer), |bank| {
                    for kind in [SequencerType::Gated, SequencerType::Polyphonic] {
                        if let Some(index) = pattern_of(bank, kind, before)
                            && let Some(pattern) = bank.get_mut(index)
                        {
                            write_pattern(sequence, kind, division, pattern);
                        }
                    }
                });
            }
        }
        if param == ParamId::Layer(LayerParam::Bpm) && layer == state.ext.selected_layer {
            state.master_bpm = value.clamp(30.0, 250.0);
        }
        let channel = state.channel();
        let _ = state
            .ext
            .encoder
            .param_for_layer(channel, layer, param, value, |_| {});
        (!edits.is_empty()).then_some((layer, edits))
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
        if let Some(program) = state.ext.desired_program.as_mut() {
            program
                .layer_mut(layer)
                .set_modulation_param(route, parameter);
        }
    }
}

/// Lets the app's MIDI inputs reach Hesper: a [`MidiReceiver`] for each.
#[derive(Clone)]
pub struct MidiInput {
    control: SynthEngineControl,
    program_loader: Sender<rev2::ProgramChange>,
    folder: Arc<Path>,
}

impl MidiInput {
    /// `folder` is Hesper's, for programs of its library. Starts the thread that
    /// loads them.
    pub(crate) fn new(control: SynthEngineControl, folder: &Path) -> Self {
        Self {
            program_loader: start_loader(control.clone(), folder.to_owned()),
            folder: folder.into(),
            control,
        }
    }

    pub fn receiver(&self) -> MidiReceiver {
        let programs = ProgramInput::new(self.program_loader.clone(), self.folder.clone());
        MidiReceiver::new(self.control.clone(), programs)
    }
}

/// Hesper at one MIDI input port. What it hears goes to the engine and, for the
/// UI, to the next [`crate::Hesper::tick`].
pub struct MidiReceiver {
    control: SynthEngineControl,
    output: MidiOutputHandle,
    decoder: rev2::ControllerDecoder,
    programs: ProgramInput,
}

impl MidiReceiver {
    fn new(control: SynthEngineControl, programs: ProgramInput) -> Self {
        Self {
            output: control.midi_output(),
            decoder: rev2::ControllerDecoder::default(),
            control,
            programs,
        }
    }
}

impl InputReceiver for MidiReceiver {
    type Output = HesperOutput;

    fn output(&self) -> &PortOutput<HesperOutput> {
        &self.output
    }

    fn listening(&self) -> Listening {
        // Multi Mode says itself which channels play, on every input.
        let parts = self.control.multi_mode().map(|multi_mode| PartChannels {
            first: multi_mode.base().index(),
            count: 2,
        });
        Listening {
            parts,
            is_own_sysex,
        }
    }

    fn clock(&mut self, event: MidiRealtimeEvent) {
        self.control.midi_realtime(event);
    }

    fn patches(&mut self, message: &[u8]) {
        if message.first() == Some(&0xf0) {
            handle_midi_sysex(message, &self.control, &self.programs);
        } else {
            self.programs.receive(message, self.control.multi_mode());
        }
    }

    fn control(&mut self, message: &[u8]) {
        handle_midi_control(message, &self.control, &mut self.decoder);
    }
}

/// Whether all that `message` holds, which may be several SysEx messages, is for a
/// Rev2. It reads the programs of a Prophet '08 too.
fn is_own_sysex(message: &[u8]) -> bool {
    let own = |model| [0xf0, rev2::program::SYSEX_MANUFACTURER, model];
    let (rev2, p08) = (
        own(rev2::program::SYSEX_MODEL),
        own(p08::program::SYSEX_MODEL),
    );
    message
        .chunk_by(|_, next| *next != 0xf0)
        .all(|message| message.starts_with(&rev2) || message.starts_with(&p08))
}

/// The layer that a channel message is for in Multi Mode.
fn layer_of(message: &[u8], control: &SynthEngineControl) -> Option<LayerId> {
    let channel = MidiChannel::from_index(*message.first()?);
    control.multi_mode()?.layer(channel)
}

/// Changes `bank` with `change` and returns the edits that do the same.
fn edits_of(bank: &mut PatternBank, change: impl FnOnce(&mut PatternBank)) -> Vec<BankEdit> {
    let before = bank.clone();
    change(bank);
    let mut edits = Vec::new();
    before.edits_to(bank, |edit| edits.push(edit));
    edits
}

/// Selects the pattern of one of the device's sequences, or an empty one.
fn select_kind(bank: &mut PatternBank, kind: SequencerType, division: ClockDivision) {
    let patterns = bank.patterns();
    let empty = || patterns.iter().position(|pattern| pattern.rows.is_empty());
    let pattern = pattern_of(bank, kind, division)
        .or_else(|| empty().map(|index| index as u8))
        .unwrap_or(patterns.len() as u8);
    if usize::from(pattern) == patterns.len() {
        bank.apply(BankEdit::Insert { pattern });
    }
    bank.apply(BankEdit::Select { pattern, now: true });
}

/// Tells the device what changed in the sequences that a layer's patterns are
/// there. While the selected one does not play the same on a Rev2, the device
/// keeps what it has.
fn send_sequences(state: &mut OutputState, layer: LayerId) {
    let channel = state.channel();
    for update in state.ext.take_sequence_updates(layer) {
        let mut messages = [[0_u8; 3]; 8];
        let mut len = 0;
        state
            .ext
            .encoder
            .sequence(channel, layer, update, |message| {
                messages[len] = message;
                len += 1;
            });
        send_messages(state, &messages[..len]);
    }
}

fn device_sequences(sequences: &ProgramSequences) -> ProgramSequences {
    ProgramSequences {
        layer_a: device_sequence(&sequences.layer_a),
        layer_b: device_sequence(&sequences.layer_b),
    }
}

/// A sequence with its lengths in its steps, as a Rev2 stores it.
fn device_sequence(sequence: &LayerSequence) -> LayerSequence {
    LayerSequence {
        gated: sequence.rev2_gated(),
        poly: sequence.rev2_poly(),
        ..*sequence
    }
}

/// The updates that turn `old` into `new`, both as a Rev2 stores them.
fn sequence_updates(old: &LayerSequence, new: &LayerSequence) -> Vec<SequenceUpdate> {
    let mut updates = Vec::new();
    if old.sequencer_type != new.sequencer_type {
        updates.push(SequenceUpdate::Type(new.sequencer_type));
    }
    if old.gated_mode != new.gated_mode {
        updates.push(SequenceUpdate::GatedMode(new.gated_mode));
    }
    for (track, (old, new)) in (0..).zip(old.gated.tracks.iter().zip(&new.gated.tracks)) {
        if old.destination != new.destination {
            updates.push(SequenceUpdate::GatedDestination {
                track,
                destination: new.destination,
            });
        }
        for (step, (old, new)) in (0..).zip(old.steps.iter().zip(&new.steps)) {
            if old != new {
                let value = *new;
                updates.push(SequenceUpdate::GatedStep { track, step, value });
            }
        }
    }
    for (step, (old, new)) in (0..).zip(old.poly.steps.iter().zip(&new.poly.steps)) {
        for (lane, (old, new)) in (0..).zip(old.lanes.iter().zip(&new.lanes)) {
            if old != new {
                let value = *new;
                updates.push(SequenceUpdate::PolyLaneStep { step, lane, value });
            }
        }
    }
    updates
}

fn resend_desired_program(state: &mut OutputState) -> bool {
    if state.connection.is_none() {
        return false;
    }
    if let Some(program) = state.ext.desired_program.as_ref() {
        let stored = program.to_stored().0;
        let mut message = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        let Ok(length) = rev2::encode::program_edit_buffer(&stored, &mut message) else {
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
        state.ext.sequences = device_sequences(&stored.sequences);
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
    for layer in [LayerId::A, LayerId::B] {
        sync_encoder_layer(state, layer, patch.layer(layer));
    }
}

fn sync_encoder_layer(state: &mut OutputState, layer: LayerId, patch: &LayerPatch) {
    let channel = state.channel();
    patch.for_each_param(|param, value| {
        let _ = state
            .ext
            .encoder
            .param_for_layer(channel, layer, param, value, |_| {});
    });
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
fn handle_midi_sysex(message: &[u8], control: &SynthEngineControl, programs: &ProgramInput) {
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
        handle_midi_sysex_message(&remaining[..=end], control, programs);
        remaining = &remaining[end + 1..];
    }
}

fn handle_midi_sysex_message(
    message: &[u8],
    control: &SynthEngineControl,
    programs: &ProgramInput,
) {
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
            Ok(stored) => control.load_midi_edit_buffer(stored),
            Err(err) => eprintln!(
                "Invalid Rev2 Program Edit Buffer message: {err:?} ({} bytes)",
                message.len()
            ),
        },
        (0x2f, rev2::program::REQUEST_PROGRAM_COMMAND) => {
            respond_rev2_program_dump_request(message, control, programs);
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
            Ok(stored) => control.load_midi_edit_buffer(stored),
            Err(err) => eprintln!(
                "Invalid Prophet '08 Program Edit Buffer message: {err:?} ({} bytes)",
                message.len()
            ),
        },
        _ => eprintln!("Unsupported SysEx message"),
    }
}

fn respond_rev2_program_dump_request(
    message: &[u8],
    control: &SynthEngineControl,
    programs: &ProgramInput,
) {
    if message.len() != rev2::REQUEST_PROGRAM_SYSEX_LEN {
        eprintln!(
            "Invalid Rev2 Request Program Dump message ({} bytes)",
            message.len()
        );
        return;
    }
    let bank = message[4];
    let program = message[5];
    let stored = (bank < 4)
        .then(|| programs.factory_slot(bank + 1, program.saturating_add(1)))
        .flatten()
        .map(|program| program.to_stored().0)
        .or_else(|| control.midi_output().cached_program())
        .unwrap_or_default();
    let mut response = [0_u8; rev2::PROGRAM_DATA_SYSEX_LEN];
    match rev2::encode::program_data(bank, program, &stored, &mut response) {
        Ok(length) => control.midi_output().send_raw(&response[..length]),
        Err(err) => eprintln!(
            "Failed to encode Rev2 Program Data response for bank {bank} program {program}: {err:?}"
        ),
    }
}

fn respond_rev2_edit_buffer_dump_request(control: &SynthEngineControl) {
    let stored = control.midi_output().cached_program().unwrap_or_default();
    let mut response = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
    match rev2::encode::program_edit_buffer(&stored, &mut response) {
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

    let Some(channel) = msg.channel() else {
        return;
    };
    let layer = layer_of(message, control);
    let play = |played| control.play_on_channel(MidiChannel::from_index(channel.index()), played);

    match msg {
        MidiMessage::NoteOn(_, note, velocity) => {
            let note = u8::from(note);
            let velocity = u8::from(velocity);
            play(if velocity > 0 {
                ControlMessage::NoteOn {
                    note,
                    velocity: velocity as f32 / 127.0,
                }
            } else {
                ControlMessage::NoteOff { note }
            });
        }
        MidiMessage::NoteOff(_, note, _) => play(ControlMessage::NoteOff {
            note: u8::from(note),
        }),
        MidiMessage::PitchBendChange(_, bend) => play(ControlMessage::PitchBend {
            value: u16::from(bend) as f32 / 16_383.0 * 2.0 - 1.0,
        }),
        MidiMessage::PolyphonicKeyPressure(_, _, pressure)
        | MidiMessage::ChannelPressure(_, pressure) => play(ControlMessage::Pressure {
            value: u8::from(pressure) as f32 / 127.0,
        }),
        MidiMessage::ControlChange(channel, controller, value) => {
            let controller = u8::from(controller);
            let value = u8::from(value);
            match controller {
                1 => play(ControlMessage::ModWheel {
                    value: value as f32 / 127.0,
                }),
                64 => play(ControlMessage::SustainPedal {
                    pressed: value >= 64,
                }),
                // The other layer plays on.
                120 | 123 if layer.is_some() => play(ControlMessage::AllNotesOff),
                // The output gets it only as Forward says.
                120 | 123 => control.end_engine_notes(),
                _ if decoder.control_change(channel.index(), controller, value, |update| {
                    let update = match layer {
                        Some(layer) => update.for_layer(layer),
                        None => update,
                    };
                    dispatch_inbound_update(control, update);
                }) => {}
                _ => play(ControlMessage::ControlChange {
                    controller,
                    value: value as f32 / 127.0,
                }),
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
        // The Rev2 records into its own sequence.
        rev2::MidiUpdate::SequencerRecording { .. } => {}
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
    use std::sync::mpsc::channel;

    use noctum_core::sequencer::{NoteStep, PatternEdit};
    use noctum_desktop_core::midi::{
        InputContext, MidiInputEntry, MidiInputFlags, Player, SharedMidiClockMode,
        offline::{OfflinePorts, PortEvent},
    };

    use super::*;
    use crate::engine::{
        AudioCommand, MidiUiUpdate, SynthEngineBridge, create_synth_engine_bridge,
    };
    use noctum_hesper::instrument::{
        EnvId, EnvParam, FilterParam, GatedDestination, GatedStep, GlobalParam, LayerIndex,
        MultiMode, PolyLaneStep, PolyNote, PolyVelocity,
    };

    fn handle_midi(
        message: &[u8],
        control: &SynthEngineControl,
        decoder: &mut rev2::ControllerDecoder,
    ) {
        if message.first() == Some(&0xf0) {
            handle_midi_sysex(message, control, &no_programs());
            return;
        }
        handle_midi_control(message, control, decoder);
    }

    /// An input whose library is empty.
    fn no_programs() -> ProgramInput {
        ProgramInput::new(channel().0, Path::new("").into())
    }

    fn stored_program_message(bank: u8, program: u8) -> [u8; rev2::PROGRAM_DATA_SYSEX_LEN] {
        let mut edit = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        rev2::encode::program_edit_buffer(&StoredProgram::default(), &mut edit).unwrap();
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

    /// What the app opens a port with.
    fn port(
        bridge: &SynthEngineBridge,
        name: &str,
        flags: &Arc<MidiInputFlags>,
        clock_mode: MidiClockMode,
    ) -> impl FnMut(u64, &[u8]) + use<> {
        let context = InputContext {
            port: name.to_owned(),
            player: Player::input(0),
            flags: flags.clone(),
            clock_mode: SharedMidiClockMode::new(clock_mode),
        };
        let mut receiver = MidiReceiver::new(bridge.control.clone(), no_programs());
        move |timestamp, message| context.deliver(&mut receiver, timestamp, message)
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
            matches!(audio.control.0.pop(), Ok(AudioCommand::Control(message)) if message == ControlMessage::SetParam { target: LayerTarget::Explicit(LayerId::A.into()), param: ParamId::Env(EnvId::Filter, EnvParam::Amount).into(), value: 1.0 })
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
        output.cache_program(&Program::default(), ProgramSequences::default());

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
        let cached = state.ext.desired_program.as_ref().unwrap();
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
                Ok(AudioCommand::Control(message)) if message == ControlMessage::SetParam { target, param: ParamId::Filter(FilterParam::Resonance).into(), value: 0.5 }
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
            matches!(audio.control.0.pop(), Ok(AudioCommand::Control(message)) if message == ControlMessage::SetParam { target: LayerTarget::Explicit(LayerId::B.into()), param: ParamId::Filter(FilterParam::Resonance).into(), value: 1.0 })
        );
    }

    #[test]
    fn output_handle_starts_disconnected() {
        let output = MidiOutputHandle::default();
        assert!(!output.is_connected());
        assert!(!output.send_program(&Program::default()));
    }

    #[test]
    fn disconnected_output_retains_patch_edits_and_clock_mode() {
        let output = MidiOutputHandle::default();
        assert!(!output.send_program(&Program::default()));

        output.send_param(LayerId::A, ParamId::Layer(LayerParam::Bpm), 137.0);
        assert!(output.set_output_clock_mode(MidiClockMode::SlaveNoStartStop));

        let state = output.lock();
        assert_eq!(
            state.ext.desired_program.as_ref().unwrap().layer_a.bpm,
            137.0
        );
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
        let mut patch = Program::default();
        patch.layer_a.bpm = 90.0;
        patch.layer_b.bpm = 150.0;
        output.cache_program(&patch, ProgramSequences::default());
        output.cache_edit_layer(LayerId::B);
        output.cache_layer_mode(LayerMode::Split);
        output.cache_split_point(72);
        output.receive_param(
            LayerTarget::Explicit(LayerId::A.into()),
            ParamId::Filter(FilterParam::Resonance),
            0.25,
        );
        output.send_param(LayerId::B, ParamId::Amp(AmpParam::PanModMode), 1.0);

        let state = output.lock();
        let cached = state.ext.desired_program.as_ref().unwrap();
        assert_eq!(state.ext.selected_layer, LayerId::B);
        assert_eq!(state.master_bpm, 150.0);
        assert_eq!(cached.mode, LayerMode::Split);
        assert_eq!(cached.split_point, 72);
        assert_eq!(cached.layer_a.filter.resonance, 0.25);
        assert_eq!(
            cached.layer_b.amplifier.pan_mod_mode,
            noctum_hesper::instrument::PanModMode::Fixed
        );
    }

    #[test]
    fn ui_topology_sends_update_the_output_cache() {
        let output = MidiOutputHandle::default();
        output.cache_program(&Program::default(), ProgramSequences::default());

        output.send_layer_mode(LayerMode::Stack);
        output.send_split_point(72);
        output.send_edit_layer(LayerId::B);
        output.send_sequencer_running(LayerId::B, true);

        let state = output.lock();
        let cached = state.ext.desired_program.as_ref().unwrap();
        assert_eq!(cached.mode, LayerMode::Stack);
        assert_eq!(cached.split_point, 72);
        assert_eq!(state.ext.selected_layer, LayerId::B);
    }

    #[test]
    fn selected_clock_is_consumed_only_in_slave_mode() {
        for (mode, expected) in [
            (MidiClockMode::Off, false),
            (MidiClockMode::Slave, true),
            (MidiClockMode::Master, false),
        ] {
            let (mut audio, bridge) = create_synth_engine_bridge(16);
            let flags = MidiInputFlags::from_entry(&MidiInputEntry::new("test input"), true);
            port(&bridge, "clock source", &flags, mode)(42, &[0xf8]);
            assert_eq!(audio.control.0.pop().is_ok(), expected, "mode={mode:?}");
        }
    }

    #[test]
    fn output_echo_cache_does_not_swallow_note_off_from_another_input_port() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let output = bridge.control.midi_output();
        {
            let mut state = output.lock();
            state.configured_port = Some("Noctum USB MIDI (development)".to_owned());
            // These model identical NoteOff messages forwarded during the
            // immediately preceding chord, still inside the echo TTL.
            state.record_echo(&[0x80, 64, 0]);
            state.record_echo(&[0x80, 62, 0]);
        }
        let flags = all_flags();

        for message in [[0x80, 64, 0], [0x80, 62, 0]] {
            port(&bridge, "Arturia MiniLab mkII", &flags, MidiClockMode::Off)(0, &message);
        }

        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::OnChannel(
                _,
                ControlMessage::NoteOff { note: 64 }
            ))
        ));
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::OnChannel(
                _,
                ControlMessage::NoteOff { note: 62 }
            ))
        ));
        assert_eq!(output.lock().recent_messages.len(), 2);
    }

    #[test]
    fn echoed_patch_is_not_applied_to_ui() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        let output = bridge.control.midi_output();
        let mut message = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        rev2::encode::program_edit_buffer(&StoredProgram::default(), &mut message).unwrap();
        {
            let mut state = output.lock();
            state.configured_port = Some("loopback".to_owned());
            state.record_echo(&message);
        }

        port(&bridge, "loopback", &all_flags(), MidiClockMode::Off)(0, &message);

        let mut updates = 0;
        bridge.view.drain_midi_ui_updates(|_| updates += 1);
        assert_eq!(updates, 0);
    }

    #[test]
    fn inbound_edit_buffer_updates_engine_and_ui_path() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let mut program = StoredProgram::from(Patch {
            mode: LayerMode::Stack,
            ..Patch::default()
        });
        program.layer_a.filter.resonance = 1.0;
        program.layer_b.filter.resonance = 0.5;
        let sequence = &mut program.sequences.layer_a;
        sequence.sequencer_type = SequencerType::Polyphonic;
        sequence.gated.tracks[0].steps[0] = GatedStep::Value(125);
        sequence.poly.steps[0].lanes[0] = NOTE;
        let mut message = [0_u8; rev2::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        rev2::encode::program_edit_buffer(&program, &mut message).unwrap();
        let mut decoder = rev2::ControllerDecoder::default();
        handle_midi(&message, &bridge.control, &mut decoder);

        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Program(patch, patterns))
                if patterns.layer_a.patterns().len() == 2 && patch.mode == noctum_hesper::instrument::LayerMode::Stack
                    && (patch.layer_b.filter.resonance - 0.5).abs() < 0.01
        ));
        let mut ui_program = None;
        bridge.view.drain_midi_ui_updates(|update| {
            if let MidiUiUpdate::Program(program) = update {
                ui_program = Some(program);
            }
        });
        let ui_program = ui_program.expect("program UI update");
        let bank = &ui_program.patterns.layer_a;
        assert_eq!(bank.selected_index(), 1);
        assert_eq!(bank.selected().rows[0].note_steps()[0].velocity, 100);
        assert_eq!(ui_program.mode, noctum_hesper::instrument::LayerMode::Stack);
        assert!((ui_program.layer_a.filter.resonance - 1.0).abs() < 0.01);
        assert!((ui_program.layer_b.filter.resonance - 0.5).abs() < 0.01);
    }

    #[test]
    fn pattern_edits_reach_the_device_while_they_fit() {
        let output = MidiOutputHandle::default();
        let stored = one_note_program();
        let program = stored.clone().into_program();
        output.cache_program(&program, stored.sequences);
        let edit = |edit| {
            output.send_pattern_edit(LayerId::A, BankEdit::Pattern { pattern: 0, edit });
            let state = output.lock();
            state.ext.sequences.layer_a
        };
        let steps = program.patterns.layer_a.selected().rows[0].note_steps();
        let set = |step, value| PatternEdit::SetNoteStep {
            row: 0,
            step,
            value,
        };
        let sent = edit(set(1, steps[0]));
        assert_eq!(sent.poly.steps[1].lanes[0], NOTE);
        let twice = NoteStep {
            repeats: 2,
            ..steps[0]
        };
        // What a Rev2 cannot play leaves the device as it is.
        assert_eq!(edit(set(2, twice)), sent);
        assert_eq!(edit(set(2, steps[0])).poly.steps[2].lanes[0], NOTE);
    }

    #[test]
    fn only_changed_steps_are_sent() {
        let mut stored = one_note_program();
        let old = device_sequence(&stored.sequences.layer_a);
        assert!(sequence_updates(&old, &old).is_empty());
        let sequence = &mut stored.sequences.layer_a;
        sequence.poly.steps[2].lanes[0] = NOTE;
        sequence.gated.tracks[1].destination = GatedDestination::Slew;
        let new = device_sequence(sequence);
        let updates = sequence_updates(&old, &new);
        assert_eq!(updates.len(), 2, "{updates:?}");
        let mut replayed = old;
        for update in updates {
            replayed.apply(update);
        }
        assert_eq!(replayed, new);
    }

    #[test]
    fn a_change_on_the_device_changes_its_pattern_in_the_engine_and_the_ui() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let stored = one_note_program();
        let program = stored.clone().into_program();
        let output = bridge.control.midi_output();
        output.cache_program(&program, stored.sequences);
        let target = LayerTarget::Explicit(LayerId::A.into());
        let receive = |update| {
            dispatch_inbound_update(&bridge.control, update);
        };
        receive(rev2::MidiUpdate::Sequence {
            target,
            update: SequenceUpdate::PolyLaneStep {
                step: 1,
                lane: 0,
                value: NOTE,
            },
        });
        receive(rev2::MidiUpdate::Param {
            target,
            param: ParamId::Layer(LayerParam::ClockDivide),
            value: ClockDivision::Eighth.index() as f32,
        });

        let mut played = program.patterns.layer_a.clone();
        audio.control.drain(|command| {
            if let AudioCommand::Control(ControlMessage::EditPattern { edit, .. }) = command {
                played.apply(edit);
            }
        });
        let mut shown = program.patterns.layer_a;
        bridge.view.drain_midi_ui_updates(|update| {
            if let MidiUiUpdate::Patterns { edits, .. } = update {
                for edit in edits {
                    shown.apply(edit);
                }
            }
        });
        assert_eq!(played, shown);
        let (sequence, misfit) = rev2_sequence(&shown, ClockDivision::Eighth);
        assert_eq!(misfit, None);
        assert_eq!(sequence.poly.steps[1].lanes[0], NOTE);
    }

    const NOTE: PolyLaneStep = PolyLaneStep {
        note: PolyNote::Note(60),
        velocity: PolyVelocity::Velocity(100),
    };

    /// Four steps with a note on the first.
    fn one_note_program() -> StoredProgram {
        let mut stored = StoredProgram::default();
        let sequence = &mut stored.sequences.layer_a;
        sequence.sequencer_type = SequencerType::Polyphonic;
        sequence.poly_length = 4;
        sequence.poly.steps[0].lanes[0] = NOTE;
        stored
    }

    #[test]
    fn a_change_on_the_device_leaves_muted_rows() {
        let step = SequenceUpdate::PolyLaneStep {
            step: 1,
            lane: 0,
            value: NOTE,
        };
        let divide = ParamId::Layer(LayerParam::ClockDivide);
        let target = LayerTarget::Explicit(LayerId::A.into());
        type Change<'a> = &'a dyn Fn(&MidiOutputHandle) -> Option<(LayerId, Vec<BankEdit>)>;
        let changes: [Change<'_>; 2] =
            [&|output| output.receive_sequence(target, step), &|output| {
                output.receive_param(target, divide, 3.0)
            }];
        for change in changes {
            let mut program = one_note_program().into_program();
            let pattern = program.patterns.layer_a.selected_mut();
            let mut muted = pattern.rows[0].clone();
            muted.settings.muted = true;
            pattern.rows.push(muted.clone()).unwrap();
            let output = MidiOutputHandle::default();
            output.cache_program(&program, program.to_stored().0.sequences);

            let (_, edits) = change(&output).unwrap();
            let mut bank = program.patterns.layer_a;
            for edit in edits {
                assert!(bank.apply(edit));
            }
            let rows = &bank.selected().rows;
            assert_eq!(rows.len(), 2);
            assert!(rows[1].settings.muted);
            assert_eq!(rows[1].steps, muted.steps);
        }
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
        let mut entry = MidiInputEntry::new("test input");
        entry.control = false;
        let flags = MidiInputFlags::from_entry(&entry, false);
        port(&bridge, "test input", &flags, MidiClockMode::Off)(0, &[0x90, 60, 100]);
        assert!(audio.control.0.pop().is_err());
    }

    #[test]
    fn selected_clock_source_routes_realtime_with_midir_timestamp() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let flags = {
            let mut entry = MidiInputEntry::new("test input");
            entry.control = false;
            entry.patches = false;
            entry.forward = false;
            MidiInputFlags::from_entry(&entry, true)
        };
        let mut receive = port(&bridge, "test input", &flags, MidiClockMode::Slave);
        receive(123_456, &[0xf8]);
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: 123_456
                }
            )))
        ));

        receive(0, &[0xfb]);
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::Control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::Continue
            )))
        ));
    }

    #[test]
    fn patches_flag_gates_sysex_messages() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        let flags = {
            let mut entry = MidiInputEntry::new("test input");
            entry.control = true;
            entry.patches = false;
            entry.forward = false;
            MidiInputFlags::from_entry(&entry, false)
        };
        let message = stored_program_message(4, 0);
        port(&bridge, "test input", &flags, MidiClockMode::Off)(0, &message);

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

    fn pops_control_event(flags: &Arc<MidiInputFlags>, message: &[u8]) -> bool {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        port(&bridge, "test input", flags, MidiClockMode::Off)(0, message);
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
        port(&bridge, "test input", &all_flags(), MidiClockMode::Off)(0, &[0x90, 60, 100]);
        assert!(matches!(
            audio.control.0.pop(),
            Ok(AudioCommand::OnChannel(
                _,
                ControlMessage::NoteOn { note: 60, .. }
            ))
        ));
    }

    #[test]
    fn another_multi_mode_ends_what_the_inputs_hold() {
        let devices = OfflinePorts::install();
        devices.plug("Rev2");
        let (_audio, bridge) = create_synth_engine_bridge(64);
        let control = &bridge.control;
        let multi_mode = |base| Some(MultiMode::new(MidiChannel::from_index(base)));
        control.set_multi_mode(multi_mode(0));
        control.set_midi_output_port(Some("Rev2"));
        control.midi_output().set_channel(15);
        let mut entry = MidiInputEntry::new("Keys");
        entry.forward = true;
        let flags = MidiInputFlags::from_entry(&entry, false);
        let mut keys = port(&bridge, "Keys", &flags, MidiClockMode::Off);
        devices.take_events();

        for message in [[0x90, 60, 9], [0x91, 60, 9], [0x92, 60, 9]] {
            keys(0, &message);
        }
        control.set_multi_mode(multi_mode(0));
        control.set_multi_mode(multi_mode(1));
        keys(0, &[0x91, 60, 9]);
        control.set_multi_mode(None);
        let sent = devices.take_events().into_iter().map(|event| match event {
            PortEvent::Sent(_, message) => message,
            event => panic!("{event}"),
        });
        assert_eq!(
            sent.collect::<Vec<_>>(),
            [
                [0x9f, 60, 9],
                [0x90, 60, 9],
                [0x80, 60, 0],
                [0x8f, 60, 0],
                [0x9f, 60, 9],
                [0x8f, 60, 0],
            ]
        );
    }

    #[test]
    fn its_own_sysex_is_told_from_that_of_others() {
        let request: &[u8] = &[0xf0, 0x01, 0x2f, 0x06, 0xf7];
        let p08 = p08_stored_program_message(0, 0);
        let other: &[u8] = &[0xf0, 0x01, 0x2d, 0x06, 0xf7];
        assert!(is_own_sysex(request));
        assert!(is_own_sysex(&p08));
        assert!(is_own_sysex(&[request, &p08].concat()));
        assert!(!is_own_sysex(other));
        assert!(!is_own_sysex(&[request, other].concat()));
        // Any device answers this one.
        assert!(!is_own_sysex(&[0xf0, 0x7e, 0x7f, 0x06, 0x01, 0xf7]));
    }

    #[test]
    fn multi_mode_gives_each_channel_its_layer_on_every_input() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        // The input's own channel does not count.
        let mut entry = MidiInputEntry::new("test input");
        entry.channel = Some(0);
        let flags = MidiInputFlags::from_entry(&entry, false);
        let base = MidiChannel::from_index(3);
        bridge.control.set_multi_mode(Some(MultiMode::new(base)));
        assert!(audio.control.0.pop().is_ok(), "the engine is told");

        let mut keys = port(&bridge, "test input", &flags, MidiClockMode::Off);
        let mut receive = |message: &[u8]| {
            keys(0, message);
            audio.control.0.pop().ok()
        };
        for channel in [base, base.next()] {
            for message in [[0x90, 60, 100], [0xb0, 64, 127], [0xb0, 123, 0]] {
                let bytes = [message[0] | channel.index(), message[1], message[2]];
                assert!(matches!(
                    receive(&bytes),
                    Some(AudioCommand::OnChannel(from, _)) if from == channel
                ));
            }
        }
        assert!(receive(&[0x90, 60, 100]).is_none());

        // Cutoff, which sets a parameter of the layer that is not edited.
        assert!(matches!(
            receive(&[0xb0 | base.next().index(), 102, 64]),
            Some(AudioCommand::Control(ControlMessage::SetParam {
                target: LayerTarget::Explicit(LayerIndex(1)),
                ..
            }))
        ));
    }
}
