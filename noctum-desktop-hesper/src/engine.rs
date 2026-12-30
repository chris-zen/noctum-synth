//! Lock-free bridge between the UI/MIDI threads and the audio thread.

use parking_lot::{Mutex, RwLock};
use rtrb::{PushError, RingBuffer};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use noctum_core::{
    VOICE_COUNT,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType},
    midi::{
        MidiChannel,
        clock::{MidiClockMode, MidiClockStatus, MidiRealtimeEvent},
    },
    sequencer::{BankEdit, PatternBank},
};
use noctum_hesper::{
    instrument::{
        ChordMemory, ControlMessage, GlobalParam, LayerId, LayerMode, LayerParam, LayerPatch,
        LayerPlaybackStatus, LayerTarget, ModDestination, ModMatrixSlot, ModRoute, ModSource,
        ModulationParam, MultiMode, ParamId, Patch, Program, ProgramPatterns, RecordedKey,
        ReverbAlgorithm, SequenceUpdate, SourceEngineKind, StoredProgram, TransportCommand,
        is_layer_setup, midi::ProgramTarget,
    },
    program::ProgramData,
};

pub use noctum_desktop_core::sequencer::SequencerPlaybackStatus;
use noctum_desktop_core::{library::LibraryPath, queue::push_waiting};

use crate::midi::MidiOutputHandle;

const CONTROL_QUEUE_CAPACITY: usize = 256;
/// Changing patterns with more edits than this would fill much of the queue.
pub const MAX_PATTERN_EDITS: usize = CONTROL_QUEUE_CAPACITY / 2;
const FEEDBACK_QUEUE_CAPACITY: usize = 1024;
const MIDI_UI_QUEUE_CAPACITY: usize = 1024;
const MIDI_PROGRAM_IMPORT_QUEUE_CAPACITY: usize = 1024;

/// Before an engine reports what plays.
const SILENT: LayerPlaybackStatus = LayerPlaybackStatus {
    mode: LayerMode::Normal,
    edit_layer: LayerId::A,
    rendered_mask: 0b01,
    degraded: false,
};

/// A parameter change originating in the MIDI decoder that the UI must mirror.
#[derive(Debug, Clone)]
pub enum MidiUiUpdate {
    Param {
        target: LayerTarget,
        param: ParamId,
        value: f32,
    },
    MasterVolume(f32),
    Modulation {
        target: LayerTarget,
        route: ModRoute,
        parameter: ModulationParam,
    },
    Patterns {
        layer: LayerId,
        edits: Vec<BankEdit>,
    },
    LayerMode(LayerMode),
    SplitPoint(u8),
    EditLayer(LayerId),
    Program(Box<Program>),
    ProgramChange(Box<MidiProgram>),
    /// Why a Program Change loaded nothing.
    ProgramChangeFailed(String),
}

/// A patch of the library that a MIDI Program Change loads.
#[derive(Debug, Clone)]
pub struct MidiProgram {
    pub target: ProgramTarget,
    pub path: LibraryPath,
    pub program: Program,
}

pub enum FeedbackMessage {
    MidiClock(MidiClockStatus),
    LayerPlayback(LayerPlaybackStatus),
    RecordedKey(RecordedKey),
    SequencerPlayback {
        layer: LayerId,
        status: SequencerPlaybackStatus,
    },
    /// Patterns that the audio thread is done with, sent back to be freed here.
    UsedPatterns(Box<ProgramPatterns>),
    /// The messages of an [`AudioCommand::Changes`], sent back likewise.
    UsedChanges(Box<[ControlMessage]>),
}

pub struct SynthFeedback {
    active_voices: Arc<AtomicUsize>,
    sender: rtrb::Producer<FeedbackMessage>,
}

impl SynthFeedback {
    pub fn set_active_voices(&self, count: usize) {
        self.active_voices.store(count, Ordering::Relaxed);
    }

    pub fn push_midi_clock(&mut self, status: MidiClockStatus) -> bool {
        self.sender.push(FeedbackMessage::MidiClock(status)).is_ok()
    }

    pub fn push_layer_playback(&mut self, status: LayerPlaybackStatus) -> bool {
        self.sender
            .push(FeedbackMessage::LayerPlayback(status))
            .is_ok()
    }

    pub fn push_recorded_key(&mut self, key: RecordedKey) -> bool {
        self.sender.push(FeedbackMessage::RecordedKey(key)).is_ok()
    }

    /// Leaves the freeing of `patterns` to the thread that reads the feedback.
    pub fn return_patterns(&mut self, patterns: Box<ProgramPatterns>) {
        self.return_used(FeedbackMessage::UsedPatterns(patterns));
    }

    /// Leaves the freeing of `changes` to the thread that reads the feedback.
    pub fn return_changes(&mut self, changes: Box<[ControlMessage]>) {
        self.return_used(FeedbackMessage::UsedChanges(changes));
    }

    fn return_used(&mut self, message: FeedbackMessage) {
        if let Err(PushError::Full(message)) = self.sender.push(message) {
            // Nobody reads the feedback. Freeing it here could block.
            std::mem::forget(message);
        }
    }

    pub fn push_sequencer_playback(
        &mut self,
        layer: LayerId,
        status: SequencerPlaybackStatus,
    ) -> bool {
        self.sender
            .push(FeedbackMessage::SequencerPlayback { layer, status })
            .is_ok()
    }
}

/// Read-only view of engine state for the UI (active voices, playback).
#[derive(Clone)]
pub struct SynthView {
    active_voices: Arc<AtomicUsize>,
    midi_clock: Arc<RwLock<Option<MidiClockStatus>>>,
    layer_playback: Arc<RwLock<LayerPlaybackStatus>>,
    recorded_keys: Arc<Mutex<VecDeque<RecordedKey>>>,
    sequencer_playback: Arc<RwLock<[SequencerPlaybackStatus; 2]>>,
    feedback_receiver: Arc<Mutex<rtrb::Consumer<FeedbackMessage>>>,
    midi_ui_receiver: Arc<Mutex<rtrb::Consumer<MidiUiUpdate>>>,
    midi_program_receiver: Arc<Mutex<rtrb::Consumer<Box<ProgramData>>>>,
    total_voices: usize,
}

impl SynthView {
    pub fn active_voices(&self) -> usize {
        self.active_voices.load(Ordering::Relaxed)
    }

    pub fn total_voices(&self) -> usize {
        self.total_voices
    }

    pub fn drain_feedback(&self) {
        let mut receiver = self.feedback_receiver.lock();
        while let Ok(message) = receiver.pop() {
            match message {
                FeedbackMessage::MidiClock(status) => {
                    *self.midi_clock.write() = Some(status);
                }
                FeedbackMessage::LayerPlayback(status) => {
                    *self.layer_playback.write() = status;
                }
                FeedbackMessage::RecordedKey(key) => self.recorded_keys.lock().push_back(key),
                FeedbackMessage::SequencerPlayback { layer, status } => {
                    self.sequencer_playback.write()[match layer {
                        LayerId::A => 0,
                        LayerId::B => 1,
                    }] = status;
                }
                FeedbackMessage::UsedPatterns(patterns) => drop(patterns),
                FeedbackMessage::UsedChanges(changes) => drop(changes),
            }
        }
    }

    pub fn layer_playback_status(&self) -> LayerPlaybackStatus {
        *self.layer_playback.read()
    }

    /// The engine is gone, and with it what it reported to play and to record.
    pub fn forget_playback(&self) {
        self.drain_feedback();
        self.take_recorded_keys();
        self.active_voices.store(0, Ordering::Relaxed);
        *self.midi_clock.write() = None;
        *self.sequencer_playback.write() = Default::default();
        *self.layer_playback.write() = SILENT;
    }

    pub fn drain_midi_ui_updates(&self, mut handler: impl FnMut(MidiUiUpdate)) {
        let mut receiver = self.midi_ui_receiver.lock();
        while let Ok(update) = receiver.pop() {
            handler(update);
        }
    }

    #[cfg(feature = "test-support")]
    pub fn has_midi_ui_updates(&self) -> bool {
        !self.midi_ui_receiver.lock().is_empty()
    }

    /// The keys played since the last call on layers that record.
    pub fn take_recorded_keys(&self) -> VecDeque<RecordedKey> {
        std::mem::take(&mut self.recorded_keys.lock())
    }

    pub fn sequencer_playback_status(&self, layer: LayerId) -> SequencerPlaybackStatus {
        self.sequencer_playback.read()[match layer {
            LayerId::A => 0,
            LayerId::B => 1,
        }]
    }

    pub fn drain_midi_program_imports(&self, mut handler: impl FnMut(ProgramData)) {
        let mut receiver = self.midi_program_receiver.lock();
        while let Ok(program) = receiver.pop() {
            handler(*program);
        }
    }
}

// `Patch` is sent by value so the audio thread never frees a `Box`.
#[allow(clippy::large_enum_variant)]
pub enum AudioCommand {
    Control(ControlMessage),
    /// A message that came in on a MIDI channel.
    OnChannel(MidiChannel, ControlMessage),
    /// The audio thread sends the patterns back with
    /// [`SynthFeedback::return_patterns`], as it must not free them.
    Program(Patch, Box<ProgramPatterns>),
    /// Layer A of a program, for one layer. Its patterns are layer A's, and all
    /// of them come back as with [`Self::Program`].
    LayerProgram(LayerId, LayerPatch, Box<ProgramPatterns>),
    /// Changes to the program that plays, all for one callback. The audio thread
    /// sends them back with [`SynthFeedback::return_changes`].
    Changes(Box<[ControlMessage]>),
}

type ControlProducer = rtrb::Producer<AudioCommand>;
type ControlConsumer = rtrb::Consumer<AudioCommand>;

/// Thread-safe handle for sending [`ControlMessage`] values to the audio thread.
#[derive(Clone)]
pub struct SynthControl {
    sender: Arc<Mutex<ControlProducer>>,
    midi_ui_sender: Arc<Mutex<rtrb::Producer<MidiUiUpdate>>>,
    midi_program_sender: Arc<Mutex<rtrb::Producer<Box<ProgramData>>>>,
    midi_output: MidiOutputHandle,
    midi_clock_status: Arc<RwLock<Option<MidiClockStatus>>>,
    output_muted: Arc<AtomicBool>,
    held_notes: Arc<Mutex<[bool; 128]>>,
    edit_layer: Arc<AtomicU8>,
    multi_mode: Arc<Mutex<Option<MultiMode>>>,
}

impl SynthControl {
    /// Plays each layer from a MIDI channel of its own, or none with `None`.
    pub fn set_multi_mode(&self, multi_mode: Option<MultiMode>) {
        let previous = std::mem::replace(&mut *self.multi_mode.lock(), multi_mode);
        if multi_mode != previous {
            // From here on the inputs are moved to other channels of the output.
            self.midi_output.release_inputs();
        }
        // The engine ends the notes, as their keys may no longer be heard.
        *self.held_notes.lock() = [false; 128];
        self.send(GlobalParam::MultiMode(multi_mode));
    }

    pub fn multi_mode(&self) -> Option<MultiMode> {
        *self.multi_mode.lock()
    }

    pub fn edit_layer(&self) -> LayerId {
        if self.edit_layer.load(Ordering::Relaxed) == 0 {
            LayerId::A
        } else {
            LayerId::B
        }
    }

    pub fn set_edit_layer(&self, layer: LayerId) {
        self.set_edit_layer_inner(layer);
        self.midi_output.send_edit_layer(layer);
    }

    pub fn set_midi_edit_layer(&self, layer: LayerId) {
        self.set_edit_layer_inner(layer);
        self.midi_output.cache_edit_layer(layer);
        self.send_midi_ui(MidiUiUpdate::EditLayer(layer));
    }

    fn set_edit_layer_inner(&self, layer: LayerId) {
        self.edit_layer.store(
            match layer {
                LayerId::A => 0,
                LayerId::B => 1,
            },
            Ordering::Relaxed,
        );
        self.send(ControlMessage::SetEditLayer(layer.into()));
    }

    pub fn set_layer_mode(&self, mode: LayerMode) {
        self.send(GlobalParam::LayerMode(mode));
        self.midi_output.send_layer_mode(mode);
    }

    pub fn set_midi_layer_mode(&self, mode: LayerMode) {
        self.send(GlobalParam::LayerMode(mode));
        self.midi_output.cache_layer_mode(mode);
        self.send_midi_ui(MidiUiUpdate::LayerMode(mode));
    }

    pub fn set_split_point(&self, split_point: u8) {
        self.send(GlobalParam::SplitPoint(split_point));
        self.midi_output.send_split_point(split_point);
    }

    pub fn set_midi_split_point(&self, split_point: u8) {
        self.send(GlobalParam::SplitPoint(split_point));
        self.midi_output.cache_split_point(split_point);
        self.send_midi_ui(MidiUiUpdate::SplitPoint(split_point));
    }

    pub fn set_modulation(
        &self,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    ) {
        self.set_layer_modulation(
            self.edit_layer(),
            route,
            enabled,
            source,
            destination,
            amount,
        );
    }

    /// Like [`Self::set_modulation`] for an explicit layer.
    pub fn set_layer_modulation(
        &self,
        layer: LayerId,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    ) {
        self.send(ControlMessage::SetModulation {
            target: LayerTarget::Explicit(layer.into()),
            slot: route.slot(),
            route: ModMatrixSlot {
                enabled,
                source,
                destination,
                amount,
            }
            .into(),
        });
        self.midi_output
            .send_modulation(layer, route, enabled, source, destination, amount);
    }

    pub fn set_param(&self, param: ParamId, value: f32) {
        self.set_layer_param(self.edit_layer(), param, value);
    }

    /// Like [`Self::set_param`] for an explicit layer.
    pub fn set_layer_param(&self, layer: LayerId, param: ParamId, value: f32) {
        self.send(ControlMessage::SetParam {
            target: LayerTarget::Explicit(layer.into()),
            param: param.into(),
            value,
        });
        if param == ParamId::Layer(LayerParam::Bpm) {
            self.midi_output.set_master_bpm(value);
        }
        self.midi_output.send_param(layer, param, value);
    }

    /// A value that a device turned: for the engine alone, as the MIDI output may
    /// lead back to the device.
    pub fn set_param_from_device(&self, layer: LayerId, param: ParamId, value: f32) {
        self.send(ControlMessage::SetParam {
            target: LayerTarget::Explicit(layer.into()),
            param: param.into(),
            value,
        });
    }

    #[cfg(test)]
    pub fn set_param_audio_only(&self, param: ParamId, value: f32) {
        self.set_target_param_audio_only(LayerTarget::Edit, param, value);
    }

    #[cfg(test)]
    pub fn set_target_param_audio_only(&self, target: LayerTarget, param: ParamId, value: f32) {
        self.send(ControlMessage::SetParam {
            target,
            param: param.into(),
            value,
        });
    }

    /// Sends a MIDI-originated parameter change to audio and mirrors it to UI.
    pub fn set_midi_param(&self, target: LayerTarget, param: ParamId, value: f32) {
        self.send(ControlMessage::SetParam {
            target,
            param: param.into(),
            value,
        });
        let pattern_edits = self.midi_output.receive_param(target, param, value);
        self.send_midi_ui(MidiUiUpdate::Param {
            target,
            param,
            value,
        });
        if let Some((layer, edits)) = pattern_edits {
            self.apply_midi_pattern_edits(layer, edits);
        }
    }

    /// Sends one MIDI-originated modulation field to audio and UI.
    pub fn set_midi_modulation_param(
        &self,
        target: LayerTarget,
        route: ModRoute,
        parameter: ModulationParam,
    ) {
        self.send(parameter.message(target, route));
        self.midi_output
            .cache_modulation_param(target, route, parameter);
        self.send_midi_ui(MidiUiUpdate::Modulation {
            target,
            route,
            parameter,
        });
    }

    /// Applies a sequencer change of a real Rev2 to the layer's patterns.
    pub fn set_midi_sequence(&self, target: LayerTarget, update: SequenceUpdate) {
        if let Some((layer, edits)) = self.midi_output.receive_sequence(target, update) {
            self.apply_midi_pattern_edits(layer, edits);
        }
    }

    fn apply_midi_pattern_edits(&self, layer: LayerId, edits: Vec<BankEdit>) {
        if edits.is_empty() {
            return;
        }
        for &edit in &edits {
            self.send(ControlMessage::EditPattern {
                target: LayerTarget::Explicit(layer.into()),
                edit,
            });
        }
        self.send_midi_ui(MidiUiUpdate::Patterns { layer, edits });
    }

    /// Changes the patterns of a layer in the engine, and in a real Rev2 while
    /// the selected one plays the same there.
    pub fn edit_pattern(&self, layer: LayerId, edit: BankEdit) {
        self.send(ControlMessage::EditPattern {
            target: LayerTarget::Explicit(layer.into()),
            edit,
        });
        self.midi_output.send_pattern_edit(layer, edit);
    }

    /// Changes a layer's patterns from `old` to `new`. Returns `false`, with
    /// nothing done, if that takes so many edits that loading the program again
    /// is better.
    pub fn change_patterns(&self, layer: LayerId, old: &PatternBank, new: &PatternBank) -> bool {
        let mut edits = Vec::new();
        old.edits_to(new, |edit| edits.push(edit));
        if edits.len() > MAX_PATTERN_EDITS {
            return false;
        }
        for edit in edits {
            self.edit_pattern(layer, edit);
        }
        true
    }

    /// Has the keys of a layer recorded into its pattern. They come back from
    /// [`SynthView::take_recorded_keys`]. MIDI has no message for it.
    pub fn record_pattern(&self, layer: LayerId, recording: bool) {
        self.send(ControlMessage::RecordPattern {
            target: LayerTarget::Explicit(layer.into()),
            recording,
        });
    }

    pub fn set_sequencer_running(&self, target: LayerTarget, running: bool) {
        let Some(layer) = LayerId::from_target(target, self.edit_layer()) else {
            return;
        };
        self.run_sequencer(LayerTarget::Explicit(layer.into()), running);
        self.midi_output.send_sequencer_running(layer, running);
    }

    /// Starts or stops the sequencers that are audible in the current patch
    /// topology. Dual-layer presets may keep their musical sequence on either
    /// layer, so Stack, Split and Multi Mode transport addresses both layers.
    pub fn set_patch_sequencers_running(
        &self,
        mode: LayerMode,
        edit_layer: LayerId,
        running: bool,
    ) {
        match mode {
            LayerMode::Normal if self.multi_mode().is_none() => {
                self.set_sequencer_running(LayerTarget::Explicit(edit_layer.into()), running)
            }
            _ => {
                for layer in [LayerId::A, LayerId::B] {
                    self.set_sequencer_running(LayerTarget::Explicit(layer.into()), running);
                }
            }
        }
    }

    pub fn set_midi_sequencer_running(&self, target: LayerTarget, running: bool) {
        self.run_sequencer(target, running);
    }

    fn run_sequencer(&self, target: LayerTarget, running: bool) {
        self.send(ControlMessage::RunSequencer {
            target,
            command: if running {
                TransportCommand::Start
            } else {
                TransportCommand::Stop
            },
        });
    }

    pub fn set_filter_oversampling(&self, oversampling: FilterOversampling) {
        self.send(GlobalParam::FilterOversampling(oversampling));
    }

    pub fn set_reverb_algorithm(&self, algorithm: ReverbAlgorithm) {
        self.send(GlobalParam::ReverbAlgorithm(algorithm));
    }

    pub fn set_control_divisor(&self, divisor: u32) {
        self.send(GlobalParam::ControlDivisor(divisor));
    }

    pub fn set_filter_type(&self, filter_type: FilterType) {
        self.send(GlobalParam::FilterType(filter_type));
    }

    pub fn set_two_pole_self_oscillation(&self, enabled: bool) {
        self.send(GlobalParam::TwoPoleSelfOscillation(enabled));
    }

    pub fn set_filter_output_saturation(&self, enabled: bool) {
        self.send(GlobalParam::FilterOutputSaturation(enabled));
    }

    pub fn set_source_engine(&self, engine: SourceEngineKind) {
        self.send(GlobalParam::SourceEngine(engine));
    }

    pub fn set_blep_method(&self, method: BandlimitingMethod) {
        self.send(GlobalParam::BlepMethod(method));
    }

    pub fn set_midi_clock_mode(&self, mode: MidiClockMode) {
        self.send(GlobalParam::MidiClockMode(mode));
        self.midi_output.set_clock_mode(mode);
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.send(GlobalParam::MasterVolume(volume));
        self.midi_output.send_master_volume(volume);
    }

    pub fn set_master_volume_audio_only(&self, volume: f32) {
        self.send(GlobalParam::MasterVolume(volume));
    }

    pub fn set_midi_master_volume(&self, volume: f32) {
        if self.output_muted.load(Ordering::Relaxed) {
            return;
        }
        self.send(GlobalParam::MasterVolume(volume));
        self.send_midi_ui(MidiUiUpdate::MasterVolume(volume));
    }

    pub fn output_muted(&self) -> bool {
        self.output_muted.load(Ordering::Relaxed)
    }

    pub fn set_output_muted(&self, muted: bool) {
        self.output_muted.store(muted, Ordering::Relaxed);
        if muted {
            self.set_master_volume_audio_only(0.0);
        }
    }

    pub fn set_midi_output_clock_mode(&self, mode: MidiClockMode) -> bool {
        self.midi_output.set_output_clock_mode(mode)
    }

    pub fn midi_realtime(&self, event: MidiRealtimeEvent) {
        self.send(ControlMessage::MidiRealtime(event));
    }

    pub fn clock_status_for_ui(&self) -> Option<MidiClockStatus> {
        *self.midi_clock_status.read()
    }

    /// Plays a note from the application (computer keyboard, MCP) on the
    /// engine and on the MIDI output.
    pub fn note_on(&self, note: u8, velocity: f32) {
        self.midi_note_on(note, velocity);
        if velocity > 0.0 {
            self.midi_output
                .send_note_on(note, (velocity * 127.0).round() as u8);
        } else {
            self.midi_output.send_note_off(note);
        }
    }

    pub fn note_off(&self, note: u8) {
        self.midi_note_off(note);
        self.midi_output.send_note_off(note);
    }

    /// Plays on the engine alone, to hear a patch while browsing.
    pub fn preview_note_on(&self, note: u8, velocity: f32) {
        self.midi_note_on(note, velocity);
    }

    pub fn preview_note_off(&self, note: u8) {
        self.midi_note_off(note);
    }

    /// Plays a MIDI-originated note on the engine only; MIDI forwarding is what
    /// decides whether the output gets it.
    pub fn midi_note_on(&self, note: u8, velocity: f32) {
        let message = ControlMessage::NoteOn { note, velocity };
        self.track_held_note(&message);
        self.send(message);
    }

    pub fn midi_note_off(&self, note: u8) {
        let message = ControlMessage::NoteOff { note };
        self.track_held_note(&message);
        self.send(message);
    }

    /// Plays what came in on a MIDI channel, on the engine only: notes, wheels,
    /// pedals and other controllers.
    pub fn play_on_channel(&self, channel: MidiChannel, message: ControlMessage) {
        self.track_held_note(&message);
        self.send_command(AudioCommand::OnChannel(channel, message));
    }

    fn track_held_note(&self, message: &ControlMessage) {
        let (note, held) = match *message {
            ControlMessage::NoteOn { note, velocity } => (note, velocity > 0.0),
            ControlMessage::NoteOff { note } => (note, false),
            _ => return,
        };
        if let Some(slot) = self.held_notes.lock().get_mut(usize::from(note)) {
            *slot = held;
        }
    }

    /// Ends all that sounds, here and on the MIDI output, whose pedals, wheels and
    /// sequencer come to rest too.
    pub fn stop_all(&self) {
        self.midi_output.release_all();
        self.all_notes_off();
    }

    /// Ends every note of the engine, but none on the MIDI output.
    pub fn end_engine_notes(&self) {
        *self.held_notes.lock() = [false; 128];
        self.send(ControlMessage::AllNotesOff);
    }

    /// Ends every note, here and on the MIDI output.
    pub fn all_notes_off(&self) {
        self.end_engine_notes();
        // Not every device honours "all notes off".
        self.midi_output.release_notes();
        for channel in 0..16 {
            self.midi_output.send_raw(&[0xB0 | channel, 123, 0]);
            self.midi_output.send_raw(&[0xB0 | channel, 120, 0]);
        }
    }

    /// Captures the unique notes currently held by UI or MIDI input.
    pub fn capture_unison_chord(&self) -> Option<ChordMemory> {
        let held = self.held_notes.lock();
        let chord = ChordMemory::from_notes(
            held.iter()
                .copied()
                .enumerate()
                .filter_map(|(note, is_held)| is_held.then_some(note as u8)),
        );
        (!chord.is_empty()).then_some(chord)
    }

    pub fn set_unison_chord(&self, chord: ChordMemory) {
        self.send(ControlMessage::SetUnisonChord {
            target: LayerTarget::Explicit(self.edit_layer().into()),
            chord,
        });
    }

    pub fn set_midi_output_port(&self, port_name: Option<&str>) -> bool {
        self.midi_output.connect(port_name)
    }

    pub fn midi_output(&self) -> MidiOutputHandle {
        self.midi_output.clone()
    }

    pub fn midi_output_connected(&self) -> bool {
        self.midi_output.is_connected()
    }

    pub fn load_program(&self, patch: &Program) {
        self.load_program_unsent(patch);
        let _ = self.midi_output.send_program(patch);
    }

    /// Loads without telling the MIDI output, for patches passed by while
    /// browsing; [`Self::send_midi_program`] sends the one stopped on.
    pub fn load_program_unsent(&self, patch: &Program) {
        self.edit_layer.store(0, Ordering::Relaxed);
        self.midi_output.set_master_bpm(patch.layer_a.bpm);
        self.send_program(patch.clone());
    }

    pub fn load_program_respecting_mute(&self, patch: &Program, muted: bool) {
        self.load_program(patch);
        if muted {
            self.mute_all_layers();
        }
    }

    /// Reloads a program after an audio-session rebind while preserving the
    /// layer currently selected in the desktop UI.
    pub fn reload_program_preserving_edit(
        &self,
        patch: &Program,
        edit_layer: LayerId,
        muted: bool,
    ) {
        self.reload_program(patch, edit_layer, muted);
        let _ = self.midi_output.send_program(patch);
        self.midi_output.send_edit_layer(edit_layer);
    }

    /// Brings the engine from the program that plays to `patch` by `changes`, so
    /// that a running pattern plays on. The MIDI output gets the whole program
    /// and the edit layer, as from [`Self::reload_program_preserving_edit`].
    pub fn change_program_in_place(
        &self,
        changes: Vec<ControlMessage>,
        patch: &Program,
        edit_layer: LayerId,
        muted: bool,
    ) {
        self.midi_output.set_master_bpm(patch.layer(edit_layer).bpm);
        push_waiting(
            &self.sender,
            AudioCommand::Changes(changes.into_boxed_slice()),
        );
        if muted {
            self.mute_all_layers();
        }
        let _ = self.midi_output.send_program(patch);
        self.midi_output.send_edit_layer(edit_layer);
    }

    /// Brings a new engine to `patch`, with no note held. The MIDI output gets
    /// nothing.
    pub fn reload_engine(&self, patch: &Program, edit_layer: LayerId, muted: bool) {
        *self.held_notes.lock() = [false; 128];
        self.send(ControlMessage::AllNotesOff);
        self.reload_program(patch, edit_layer, muted);
    }

    fn reload_program(&self, patch: &Program, edit_layer: LayerId, muted: bool) {
        self.edit_layer.store(
            match edit_layer {
                LayerId::A => 0,
                LayerId::B => 1,
            },
            Ordering::Relaxed,
        );
        self.midi_output.set_master_bpm(patch.layer(edit_layer).bpm);
        self.send_program(patch.clone());
        self.send(ControlMessage::SetEditLayer(edit_layer.into()));
        if muted {
            self.mute_all_layers();
        }
    }

    /// Sends a complete program to the selected MIDI output without changing local state.
    pub fn send_midi_program(&self, program: &Program) -> bool {
        self.midi_output.send_program(program)
    }

    /// Applies a MIDI edit-buffer dump without echoing it to MIDI output.
    /// Stored-program dumps use the background import queue instead.
    pub fn load_midi_edit_buffer(&self, stored: StoredProgram) {
        let sequences = stored.sequences;
        let program = stored.into_program();
        self.edit_layer.store(0, Ordering::Relaxed);
        self.midi_output.set_master_bpm(program.layer_a.bpm);
        self.midi_output.cache_program(&program, sequences);
        self.send_program(program.clone());
        self.send_midi_ui(MidiUiUpdate::Program(Box::new(program)));
    }

    /// Loads what a MIDI Program Change chose, without echoing it to MIDI output.
    pub fn load_midi_program(&self, loaded: MidiProgram) {
        let program = &loaded.program;
        match loaded.target {
            ProgramTarget::Whole => {
                self.edit_layer.store(0, Ordering::Relaxed);
                self.midi_output.set_master_bpm(program.layer_a.bpm);
                self.midi_output
                    .cache_program(program, program.to_stored().0.sequences);
                self.send_program(program.clone());
            }
            ProgramTarget::Layer(layer) => {
                self.midi_output.cache_layer_program(layer, program);
                let mut patterns = program.patterns.clone();
                // The audio thread must neither free memory nor allocate it.
                patterns.layer_b.clear();
                patterns.reserve();
                push_waiting(
                    &self.sender,
                    AudioCommand::LayerProgram(layer, program.layer_a.clone(), Box::new(patterns)),
                );
            }
        }
        self.send_midi_ui(MidiUiUpdate::ProgramChange(Box::new(loaded)));
    }

    pub fn report_midi_program_error(&self, error: String) {
        eprintln!("{error}");
        self.send_midi_ui(MidiUiUpdate::ProgramChangeFailed(error));
    }

    pub fn mute_all_layers(&self) {
        self.set_output_muted(true);
    }

    pub fn queue_midi_program(&self, program: ProgramData) -> bool {
        self.midi_program_sender
            .lock()
            .push(Box::new(program))
            .is_ok()
    }

    fn send(&self, message: impl Into<ControlMessage>) {
        self.send_command(AudioCommand::Control(message.into()));
    }

    fn send_command(&self, command: AudioCommand) {
        let (AudioCommand::Control(message) | AudioCommand::OnChannel(_, message)) = &command
        else {
            return;
        };
        let reliable = is_layer_setup(message)
            || matches!(
                message,
                ControlMessage::NoteOn { .. }
                    | ControlMessage::NoteOff { .. }
                    | ControlMessage::AllNotesOff
                    | ControlMessage::SustainPedal { .. }
                    | ControlMessage::EditPattern { .. }
                    | ControlMessage::RecordPattern { .. }
                    | ControlMessage::RunSequencer { .. }
            );
        if reliable {
            push_waiting(&self.sender, command);
        } else {
            let _ = self.sender.lock().push(command);
        }
    }

    fn send_program(&self, program: Program) {
        let Program {
            patch,
            mut patterns,
        } = program;
        // The audio thread must not allocate memory for an edit.
        patterns.reserve();
        push_waiting(
            &self.sender,
            AudioCommand::Program(patch, Box::new(patterns)),
        );
    }

    fn send_midi_ui(&self, update: MidiUiUpdate) {
        let reliable = matches!(
            &update,
            MidiUiUpdate::LayerMode(_)
                | MidiUiUpdate::SplitPoint(_)
                | MidiUiUpdate::EditLayer(_)
                | MidiUiUpdate::Patterns { .. }
                | MidiUiUpdate::Program(_)
                | MidiUiUpdate::ProgramChange(_)
                | MidiUiUpdate::ProgramChangeFailed(_)
        );
        if reliable {
            push_waiting(&self.midi_ui_sender, update);
        } else {
            let _ = self.midi_ui_sender.lock().push(update);
        }
    }
}

pub struct SynthControlReceiver(pub ControlConsumer);

impl SynthControlReceiver {
    pub fn drain<F: FnMut(AudioCommand)>(&mut self, mut handler: F) {
        while let Ok(command) = self.0.pop() {
            handler(command);
        }
    }
}

/// UI/MIDI-facing half of the engine bridge (control sender + state view).
/// Clones share it. It outlives the audio sessions.
#[derive(Clone)]
pub struct SynthBridge {
    pub(crate) control: SynthControl,
    pub(crate) view: SynthView,
}

impl SynthBridge {
    /// A bridge that no engine reads yet: [`Self::rebind`] gives the end for one.
    pub fn new() -> Self {
        create_synth_engine_bridge(VOICE_COUNT).1
    }

    /// Makes new queues for a new audio session and returns the engine's end of
    /// them. What was sent before is lost.
    pub fn rebind(&self) -> SynthAudio {
        rebind_audio_channels(self)
    }
}

impl Default for SynthBridge {
    fn default() -> Self {
        Self::new()
    }
}

/// Audio-thread half of the engine bridge (control receiver + feedback sender).
pub struct SynthAudio {
    pub(crate) control: SynthControlReceiver,
    pub(crate) feedback: SynthFeedback,
}

/// Creates the control ring buffer and UI-facing engine bridge.
pub fn create_synth_engine_bridge(total_voices: usize) -> (SynthAudio, SynthBridge) {
    let (feedback_sender, feedback_receiver) = RingBuffer::new(FEEDBACK_QUEUE_CAPACITY);
    let (control_sender, control_receiver) = RingBuffer::new(CONTROL_QUEUE_CAPACITY);
    let (midi_ui_sender, midi_ui_receiver) = RingBuffer::new(MIDI_UI_QUEUE_CAPACITY);
    let (midi_program_sender, midi_program_receiver) =
        RingBuffer::new(MIDI_PROGRAM_IMPORT_QUEUE_CAPACITY);
    let active_voices = Arc::new(AtomicUsize::new(0));
    let midi_clock = Arc::new(RwLock::new(None));
    let layer_playback = Arc::new(RwLock::new(SILENT));
    let recorded_keys = Arc::new(Mutex::new(VecDeque::new()));
    let sequencer_playback = Arc::new(RwLock::new([SequencerPlaybackStatus::default(); 2]));
    let edit_layer = Arc::new(AtomicU8::new(0));
    let feedback_receiver = Arc::new(Mutex::new(feedback_receiver));

    let bridge = SynthBridge {
        control: SynthControl {
            sender: Arc::new(Mutex::new(control_sender)),
            midi_ui_sender: Arc::new(Mutex::new(midi_ui_sender)),
            midi_program_sender: Arc::new(Mutex::new(midi_program_sender)),
            midi_output: MidiOutputHandle::default(),
            midi_clock_status: midi_clock.clone(),
            output_muted: Arc::new(AtomicBool::new(false)),
            held_notes: Arc::new(Mutex::new([false; 128])),
            edit_layer,
            multi_mode: Arc::default(),
        },
        view: SynthView {
            active_voices: active_voices.clone(),
            midi_clock,
            layer_playback,
            recorded_keys,
            sequencer_playback,
            feedback_receiver,
            midi_ui_receiver: Arc::new(Mutex::new(midi_ui_receiver)),
            midi_program_receiver: Arc::new(Mutex::new(midi_program_receiver)),
            total_voices,
        },
    };
    let audio = SynthAudio {
        control: SynthControlReceiver(control_receiver),
        feedback: SynthFeedback {
            active_voices,
            sender: feedback_sender,
        },
    };
    (audio, bridge)
}

/// Allocates fresh control and feedback ring buffers and rebinds the UI/view
/// ends. Returns the audio-thread ends for a new CPAL session.
pub fn rebind_audio_channels(bridge: &SynthBridge) -> SynthAudio {
    let (control_sender, control_receiver) = RingBuffer::new(CONTROL_QUEUE_CAPACITY);
    let (feedback_sender, feedback_receiver) = RingBuffer::new(FEEDBACK_QUEUE_CAPACITY);
    *bridge.control.sender.lock() = control_sender;
    *bridge.view.feedback_receiver.lock() = feedback_receiver;
    SynthAudio {
        control: SynthControlReceiver(control_receiver),
        feedback: SynthFeedback {
            active_voices: bridge.view.active_voices.clone(),
            sender: feedback_sender,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread, time::Duration};

    use super::*;
    use noctum_hesper::instrument::{FilterParam, LayerIndex, LayerPatch};

    /// Long for a send, short for a person who waits for the test to fail.
    const HANGS_AFTER: Duration = Duration::from_secs(10);

    #[test]
    fn chord_capture_tracks_unique_held_notes_and_releases() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        bridge.control.note_on(64, 1.0);
        bridge.control.note_on(67, 0.8);
        bridge.control.note_on(72, 0.7);
        assert_eq!(
            bridge.control.capture_unison_chord().unwrap().intervals(),
            &[0, 3, 8]
        );
        bridge.control.note_off(67);
        assert_eq!(
            bridge.control.capture_unison_chord().unwrap().intervals(),
            &[0, 8]
        );
        bridge.control.all_notes_off();
        assert!(bridge.control.capture_unison_chord().is_none());
    }

    #[test]
    fn program_load_queues_one_complete_program_command() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let patch = LayerPatch {
            unison_chord: ChordMemory::from_notes([60, 64, 67]),
            ..Default::default()
        };
        let program = Program::from(Patch {
            layer_a: patch.clone(),
            ..Patch::default()
        });
        bridge.control.load_program(&program);
        let mut first = None;
        audio.control.drain(|message| {
            if first.is_none() {
                first = Some(message);
            }
        });
        match first {
            Some(AudioCommand::Program(queued, _)) => {
                assert_eq!(queued.layer_a.unison_chord, patch.unison_chord)
            }
            _ => panic!("program load must queue one complete program"),
        }
    }

    #[test]
    fn note_event_waits_for_control_ring_capacity_instead_of_being_dropped() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        for value in 0..CONTROL_QUEUE_CAPACITY {
            bridge
                .control
                .set_param_audio_only(ParamId::Filter(FilterParam::Cutoff), value as f32);
        }

        let control = bridge.control.clone();
        let note_thread = std::thread::spawn(move || control.note_on(72, 1.0));
        let mut found_note = false;
        audio.control.drain(|message| {
            found_note |= matches!(
                message,
                AudioCommand::Control(ControlMessage::NoteOn { note: 72, .. })
            );
        });
        note_thread.join().unwrap();

        audio.control.drain(|message| {
            found_note |= matches!(
                message,
                AudioCommand::Control(ControlMessage::NoteOn { note: 72, .. })
            );
        });
        assert!(found_note, "NoteOn must survive a saturated control ring");
    }

    #[test]
    fn a_full_queue_that_nobody_reads_holds_no_send_up() {
        let (audio, bridge) = create_synth_engine_bridge(16);
        fill_control_queue(&bridge);
        for _ in 0..MIDI_UI_QUEUE_CAPACITY {
            bridge.control.send_midi_ui(MidiUiUpdate::MasterVolume(0.5));
        }
        // What is left of the bridge after a failed start, with the window gone.
        drop(audio);
        let SynthBridge { control, view } = bridge;
        drop(view);

        let (done, returned) = mpsc::channel();
        thread::spawn(move || {
            control.note_on(72, 1.0);
            control.load_program_unsent(&Program::default());
            control.load_midi_program(MidiProgram {
                target: ProgramTarget::Layer(LayerId::B),
                path: LibraryPath::root(),
                program: Program::default(),
            });
            control.set_midi_edit_layer(LayerId::B);
            done.send(()).unwrap();
        });
        returned
            .recv_timeout(HANGS_AFTER)
            .expect("a send waits for a reader that is gone");
    }

    #[test]
    fn a_program_waits_for_a_slow_reader() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        fill_control_queue(&bridge);
        let (sender, returned) = send_program_aside(&bridge);

        assert!(
            returned.recv_timeout(Duration::from_millis(50)).is_err(),
            "the queue is full, and its reader is alive"
        );
        // One free place is enough.
        audio.control.0.pop().unwrap();
        returned.recv_timeout(HANGS_AFTER).unwrap();
        sender.join().unwrap();
        assert!(received_program(&mut audio));
    }

    #[test]
    fn a_waiting_program_goes_to_the_next_audio_session() {
        let (audio, bridge) = create_synth_engine_bridge(16);
        fill_control_queue(&bridge);
        let (sender, returned) = send_program_aside(&bridge);
        assert!(returned.recv_timeout(Duration::from_millis(50)).is_err());

        let mut next = rebind_audio_channels(&bridge);
        returned.recv_timeout(HANGS_AFTER).unwrap();
        sender.join().unwrap();
        assert!(received_program(&mut next));
        drop(audio);
    }

    #[test]
    fn topology_event_waits_for_control_ring_capacity_instead_of_being_dropped() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        for value in 0..CONTROL_QUEUE_CAPACITY {
            bridge
                .control
                .set_param_audio_only(ParamId::Filter(FilterParam::Cutoff), value as f32);
        }

        let control = bridge.control.clone();
        let topology_thread = std::thread::spawn(move || control.set_layer_mode(LayerMode::Split));
        let mut found_mode = false;
        audio.control.drain(|message| {
            found_mode |= matches!(
                message,
                AudioCommand::Control(message)
                    if message == GlobalParam::LayerMode(LayerMode::Split).into()
            );
        });
        topology_thread.join().unwrap();

        audio.control.drain(|message| {
            found_mode |= matches!(
                message,
                AudioCommand::Control(message)
                    if message == GlobalParam::LayerMode(LayerMode::Split).into()
            );
        });
        assert!(found_mode, "topology state must survive a saturated ring");
    }

    #[test]
    fn midi_master_volume_is_ignored_while_output_is_muted() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        bridge.control.mute_all_layers();
        assert!(bridge.control.output_muted());
        bridge.control.set_midi_master_volume(0.25);

        let mut saw_master = false;
        bridge.view.drain_midi_ui_updates(|update| {
            saw_master |= matches!(update, MidiUiUpdate::MasterVolume(_));
        });
        assert!(!saw_master);

        let mut saw_engine_master = false;
        audio.control.drain(|command| {
            saw_engine_master |= matches!(
                command,
                AudioCommand::Control(message)
                    if matches!(GlobalParam::from_message(&message), Some(GlobalParam::MasterVolume(volume)) if volume > 0.0)
            );
        });
        assert!(
            !saw_engine_master,
            "muted MIDI master must not unmute the engine"
        );

        bridge.control.set_output_muted(false);
        assert!(!bridge.control.output_muted());
        bridge.control.set_midi_master_volume(0.25);
        let mut restored = None;
        bridge.view.drain_midi_ui_updates(|update| {
            if let MidiUiUpdate::MasterVolume(volume) = update {
                restored = Some(volume);
            }
        });
        assert_eq!(restored, Some(0.25));
    }

    #[test]
    fn critical_midi_ui_update_waits_for_capacity_instead_of_being_dropped() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        for value in 0..MIDI_UI_QUEUE_CAPACITY {
            bridge.control.send_midi_ui(MidiUiUpdate::Param {
                target: LayerTarget::Edit,
                param: ParamId::Filter(FilterParam::Cutoff),
                value: value as f32,
            });
        }

        let control = bridge.control.clone();
        let update_thread = std::thread::spawn(move || control.set_midi_edit_layer(LayerId::B));
        let mut found_edit = false;
        bridge.view.drain_midi_ui_updates(|update| {
            found_edit |= matches!(update, MidiUiUpdate::EditLayer(LayerId::B));
        });
        update_thread.join().unwrap();

        bridge.view.drain_midi_ui_updates(|update| {
            found_edit |= matches!(update, MidiUiUpdate::EditLayer(LayerId::B));
        });
        assert!(
            found_edit,
            "critical UI state must survive a saturated ring"
        );
    }

    #[test]
    fn audio_rebind_reload_preserves_selected_edit_layer_in_command_order() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        let patch = Program::from(Patch {
            mode: LayerMode::Stack,
            ..Patch::default()
        });

        bridge
            .control
            .reload_program_preserving_edit(&patch, LayerId::B, false);

        assert_eq!(bridge.control.edit_layer(), LayerId::B);
        let mut commands = Vec::new();
        audio.control.drain(|command| commands.push(command));
        assert!(matches!(commands.first(), Some(AudioCommand::Program(..))));
        assert!(
            matches!(commands.get(1), Some(AudioCommand::Control(message)) if *message == ControlMessage::SetEditLayer(LayerId::B.into()))
        );
    }

    #[test]
    fn local_patch_load_does_not_generate_midi_ui_updates() {
        let (_audio, bridge) = create_synth_engine_bridge(16);
        bridge.control.load_program(&Program::default());
        let mut updates = 0;
        bridge.view.drain_midi_ui_updates(|_| updates += 1);
        assert_eq!(updates, 0);
    }

    #[test]
    fn dual_layer_patch_transport_addresses_both_sequencers() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        bridge
            .control
            .set_patch_sequencers_running(LayerMode::Stack, LayerId::A, true);

        let mut targets = Vec::new();
        audio.control.drain(|command| {
            if let AudioCommand::Control(ControlMessage::RunSequencer {
                target: LayerTarget::Explicit(layer),
                command: TransportCommand::Start,
            }) = command
            {
                targets.push(LayerId::try_from(layer).unwrap());
            }
        });
        assert_eq!(targets, [LayerId::A, LayerId::B]);

        bridge
            .control
            .set_patch_sequencers_running(LayerMode::Normal, LayerId::B, true);
        targets.clear();
        audio.control.drain(|command| {
            if let AudioCommand::Control(ControlMessage::RunSequencer {
                target: LayerTarget::Explicit(layer),
                command: TransportCommand::Start,
            }) = command
            {
                targets.push(LayerId::try_from(layer).unwrap());
            }
        });
        assert_eq!(targets, [LayerId::B]);
    }

    #[test]
    fn ui_layer_and_transport_controls_enqueue_audio_commands() {
        let (mut audio, bridge) = create_synth_engine_bridge(16);
        bridge.control.set_layer_mode(LayerMode::Split);
        bridge.control.set_split_point(72);
        bridge.control.set_edit_layer(LayerId::B);
        bridge
            .control
            .set_sequencer_running(LayerTarget::Explicit(LayerId::B.into()), true);

        let mut saw_mode = false;
        let mut saw_split = false;
        let mut saw_edit = false;
        let mut saw_running = false;
        audio.control.drain(|command| match command {
            AudioCommand::Control(message)
                if message == GlobalParam::LayerMode(LayerMode::Split).into() =>
            {
                saw_mode = true
            }
            AudioCommand::Control(message) if message == GlobalParam::SplitPoint(72).into() => {
                saw_split = true
            }
            AudioCommand::Control(message)
                if message == ControlMessage::SetEditLayer(LayerId::B.into()) =>
            {
                saw_edit = true
            }
            AudioCommand::Control(ControlMessage::RunSequencer {
                target: LayerTarget::Explicit(LayerIndex(1)),
                command: TransportCommand::Start,
            }) => saw_running = true,
            _ => {}
        });
        assert!(saw_mode && saw_split && saw_edit && saw_running);
    }

    fn fill_control_queue(bridge: &SynthBridge) {
        for value in 0..CONTROL_QUEUE_CAPACITY {
            bridge
                .control
                .set_param_audio_only(ParamId::Filter(FilterParam::Cutoff), value as f32);
        }
    }

    /// Loads a program from another thread, which reports once that returned.
    fn send_program_aside(bridge: &SynthBridge) -> (thread::JoinHandle<()>, mpsc::Receiver<()>) {
        let control = bridge.control.clone();
        let (done, returned) = mpsc::channel();
        let sender = thread::spawn(move || {
            control.load_program_unsent(&Program::default());
            done.send(()).unwrap();
        });
        (sender, returned)
    }

    fn received_program(audio: &mut SynthAudio) -> bool {
        let mut received = false;
        audio
            .control
            .drain(|command| received |= matches!(command, AudioCommand::Program(..)));
        received
    }
}
