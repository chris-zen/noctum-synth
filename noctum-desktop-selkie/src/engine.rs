//! The queues between the UI and MIDI threads and the engine on the audio thread.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use parking_lot::Mutex;
use rtrb::{PushError, RingBuffer};

use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget, TransportCommand},
    midi::MidiChannel,
    midi::clock::{MidiClockMode, MidiClockStatus, MidiRealtimeEvent},
    sequencer::{BankEdit, KeyEvent, PatternBank},
};
use noctum_desktop_core::{queue::push_waiting, sequencer::SequencerPlaybackStatus};
use noctum_selkie::{
    GlobalParam, MAX_TIMBRES, Multi, ParamId, Patch, Program, SynthEngine, Zone,
    midi::ALL_SOUND_OFF,
};

const COMMAND_QUEUE_CAPACITY: usize = 256;
/// Changing patterns with more edits than this would fill much of the queue.
const MAX_PATTERN_EDITS: usize = COMMAND_QUEUE_CAPACITY / 2;
/// Enough for a window that is not drawn for a while.
const FEEDBACK_QUEUE_CAPACITY: usize = 1024;

/// What goes to the engine. A patch goes by value, so that the audio thread frees
/// nothing, and patterns come back as [`Feedback::UsedPatterns`].
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum EngineCommand {
    Control(ControlMessage),
    /// Another sound for a layer, under the patterns that play.
    Patch(usize, Patch),
    /// A layer's sound and patterns.
    Program(usize, Patch, Box<PatternBank>),
    /// 1, 2 or 4 layers.
    Layers(usize),
    Zone(usize, Zone),
    /// A key of a MIDI channel, pressed with a velocity or let go.
    Note(MidiChannel, u8, Option<f32>),
}

/// Does `command` to the engine. Patterns that it is done with wait in it, see
/// [`SynthEngine::take_used_patterns`].
pub(crate) fn apply_command<Memory: AsMut<[f32]>>(
    engine: &mut SynthEngine<Memory, Box<PatternBank>>,
    command: EngineCommand,
) {
    match command {
        EngineCommand::Control(message) => engine.handle_control(message),
        EngineCommand::Patch(layer, patch) => engine.apply_timbre_patch(layer, &patch),
        EngineCommand::Program(layer, patch, patterns) => {
            engine.apply_timbre_patch(layer, &patch);
            engine.set_timbre_patterns(layer, Some(patterns));
        }
        EngineCommand::Layers(count) => engine.set_timbre_count(count),
        EngineCommand::Zone(layer, zone) => engine.set_zone(layer, zone),
        EngineCommand::Note(channel, note, Some(velocity)) => {
            engine.note_on_from(Some(channel), note, velocity);
        }
        EngineCommand::Note(channel, note, None) => engine.note_off_from(Some(channel), note),
    }
}

/// What the sequencer of each layer does.
pub type Playback = [SequencerPlaybackStatus; MAX_TIMBRES];

/// What the engine reports.
#[derive(Debug)]
pub enum Feedback {
    /// What it makes of the MIDI clock, when that changed.
    Clock(MidiClockStatus),
    /// What the sequencer does, when that changed.
    Playback(Playback),
    /// A key played while a layer records.
    RecordedKey(usize, KeyEvent),
    /// Patterns that it is done with, to be freed by whoever reads this.
    UsedPatterns(Box<PatternBank>),
}

/// The audio thread's side of an [`EngineBridge`], for one session.
pub struct EngineAudio {
    pub(crate) commands: rtrb::Consumer<EngineCommand>,
    pub(crate) feedback: rtrb::Producer<Feedback>,
    pub(crate) active_voices: Arc<AtomicUsize>,
}

impl EngineAudio {
    /// Leaves the freeing of `patterns` to the thread that reads the feedback.
    pub(crate) fn return_patterns(&mut self, patterns: Box<PatternBank>) {
        if let Err(PushError::Full(message)) = self.feedback.push(Feedback::UsedPatterns(patterns))
        {
            // Nobody reads the feedback. Freeing it here could block.
            std::mem::forget(message);
        }
    }
}

/// The UI's side: [`EngineControl`] plays the engine, and the rest is what it
/// reports.
#[derive(Clone)]
pub struct EngineBridge {
    pub(crate) control: EngineControl,
    feedback: Arc<Mutex<rtrb::Consumer<Feedback>>>,
    active_voices: Arc<AtomicUsize>,
}

impl EngineBridge {
    /// A bridge that no engine reads yet: [`Self::rebind`] gives the end for one.
    pub fn new() -> Self {
        let (sender, _) = RingBuffer::new(1);
        let (_, feedback) = RingBuffer::new(1);
        Self {
            control: EngineControl {
                sender: Arc::new(Mutex::new(sender)),
            },
            feedback: Arc::new(Mutex::new(feedback)),
            active_voices: Arc::default(),
        }
    }

    /// Makes new queues for a new audio session and returns the engine's end of
    /// them. What was sent before is lost.
    pub fn rebind(&self) -> EngineAudio {
        let (sender, commands) = RingBuffer::new(COMMAND_QUEUE_CAPACITY);
        let (feedback, feedback_receiver) = RingBuffer::new(FEEDBACK_QUEUE_CAPACITY);
        *self.control.sender.lock() = sender;
        *self.feedback.lock() = feedback_receiver;
        EngineAudio {
            commands,
            feedback,
            active_voices: self.active_voices.clone(),
        }
    }

    /// What the engine reported since the last call.
    pub(crate) fn take_feedback(&self) -> Vec<Feedback> {
        let mut feedback = self.feedback.lock();
        std::iter::from_fn(|| feedback.pop().ok()).collect()
    }

    pub(crate) fn active_voices(&self) -> usize {
        self.active_voices.load(Ordering::Relaxed)
    }
}

impl Default for EngineBridge {
    fn default() -> Self {
        Self::new()
    }
}

/// Sends messages to the engine from any thread but the audio thread.
#[derive(Clone)]
pub struct EngineControl {
    sender: Arc<Mutex<rtrb::Producer<EngineCommand>>>,
}

impl EngineControl {
    /// Plays another setup. If the sequencer runs and the layers are as many, it starts
    /// on the new patterns.
    pub fn play_multi(&self, multi: &Multi) {
        self.queue(EngineCommand::Layers(multi.count()), true);
        for (layer, found) in multi.layers().iter().enumerate() {
            self.set_zone(layer, found.zone);
            self.play_program(layer, &found.program);
        }
    }

    /// Gives a layer another sound and other patterns.
    pub fn play_program(&self, layer: usize, program: &Program) {
        let patterns = Box::new(program.patterns.clone());
        self.queue(EngineCommand::Program(layer, program.patch, patterns), true);
    }

    /// Changes the sound alone; a note that sounds fades to it, and a pattern plays on.
    pub fn play_patch(&self, layer: usize, patch: &Patch) {
        self.queue(EngineCommand::Patch(layer, *patch), true);
    }

    pub fn set_zone(&self, layer: usize, zone: Zone) {
        self.queue(EngineCommand::Zone(layer, zone), true);
    }

    /// The layer that the knobs of the MIDI inputs turn.
    pub fn set_edit_layer(&self, layer: usize) {
        self.send(ControlMessage::SetEditLayer(layer_index(layer)));
    }

    pub fn set_param(&self, layer: usize, id: ParamId, value: f32) {
        self.send(ControlMessage::SetParam {
            target: target(layer),
            param: id.into(),
            value,
        });
    }

    pub fn edit_pattern(&self, layer: usize, edit: BankEdit) {
        self.send(ControlMessage::EditPattern {
            target: target(layer),
            edit,
        });
    }

    /// Brings the patterns of a layer from `old` to `new`, and a running one plays on.
    /// Returns `false`, with nothing done, if that takes so many edits that playing the
    /// program again is better.
    pub fn change_patterns(&self, layer: usize, old: &PatternBank, new: &PatternBank) -> bool {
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

    /// Has the keys of a layer recorded, which come back as [`Feedback::RecordedKey`].
    pub fn record_pattern(&self, layer: usize, recording: bool) {
        self.send(ControlMessage::RecordPattern {
            target: target(layer),
            recording,
        });
    }

    pub fn run_sequencer(&self, layer: usize, running: bool) {
        self.send(ControlMessage::RunSequencer {
            target: target(layer),
            command: if running {
                TransportCommand::Start
            } else {
                TransportCommand::Stop
            },
        });
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.send(GlobalParam::MasterVolume(volume).into());
    }

    pub fn set_midi_clock_mode(&self, mode: MidiClockMode) {
        self.send(GlobalParam::MidiClockMode(mode).into());
    }

    pub fn midi_realtime(&self, event: MidiRealtimeEvent) {
        self.send(ControlMessage::MidiRealtime(event));
    }

    pub fn note_on(&self, note: u8, velocity: f32) {
        self.send(ControlMessage::NoteOn { note, velocity });
    }

    pub fn note_off(&self, note: u8) {
        self.send(ControlMessage::NoteOff { note });
    }

    /// A key of a MIDI channel, which only the layers of that channel hear.
    pub(crate) fn note_from(&self, channel: MidiChannel, note: u8, velocity: Option<f32>) {
        self.queue(EngineCommand::Note(channel, note, velocity), true);
    }

    /// Lifts the pedal, brings the pitch wheel back to the middle and the mod
    /// wheel down, and lets go of the aftertouch.
    pub fn reset_controllers(&self) {
        for message in noctum_selkie::midi::RESET {
            self.send(message);
        }
    }

    /// Lets go of all that is held: keys, pedal and wheels. For when the input
    /// that holds them may never let go.
    pub fn let_go(&self) {
        self.send(ControlMessage::AllNotesOff);
        self.reset_controllers();
    }

    /// Lets go of all that is held and cuts off all that sounds, echoes and reverb
    /// too.
    pub fn panic(&self) {
        self.send(ControlMessage::ControlChange {
            controller: ALL_SOUND_OFF,
            value: 0.0,
        });
        self.reset_controllers();
    }

    /// Queues a message. A full queue drops the change of a parameter, but notes and
    /// the pedal wait for room, so that no note hangs, and so do the wheels and the
    /// aftertouch, which must come back to rest.
    pub(crate) fn send(&self, message: ControlMessage) {
        let reliable = !matches!(
            message,
            ControlMessage::SetParam { .. } | ControlMessage::SetGlobalParam { .. }
        );
        self.queue(EngineCommand::Control(message), reliable);
    }

    fn queue(&self, command: EngineCommand, reliable: bool) {
        if reliable {
            push_waiting(&self.sender, command);
        } else {
            let _ = self.sender.lock().push(command);
        }
    }
}

fn layer_index(layer: usize) -> LayerIndex {
    LayerIndex(layer as u8)
}

fn target(layer: usize) -> LayerTarget {
    LayerTarget::Explicit(layer_index(layer))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use noctum_selkie::{ParamId, Patch};

    use crate::engine::{EngineBridge, EngineCommand};

    #[test]
    fn a_queue_that_nobody_reads_holds_nothing_up() {
        let bridge = EngineBridge::new();
        let started = Instant::now();
        drop(bridge.rebind());
        for round in 0..1_000_u32 {
            bridge.control.play_patch(0, &Patch::default());
            bridge.control.set_param(0, ParamId::ResonatorDamping, 0.5);
            bridge.control.note_on(48, 1.0);
            bridge.control.note_off(48);
            if round == 500 {
                bridge.control.panic();
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60));
    }

    /// A whole patch does not get lost behind knobs that were turned.
    #[test]
    fn a_patch_waits_for_a_slow_reader() {
        let bridge = EngineBridge::new();
        let mut audio = bridge.rebind();
        for step in 0..1_000 {
            let value = step as f32 / 1_000.0;
            bridge
                .control
                .set_param(0, ParamId::ResonatorDamping, value);
        }
        let mut patch = Patch::default();
        patch.set_param(ParamId::ResonatorDamping, 0.9);
        let control = bridge.control.clone();
        let sending = std::thread::spawn(move || control.play_patch(0, &patch));
        let mut last = None;
        while last != Some(EngineCommand::Patch(0, patch)) {
            last = audio.commands.pop().ok().or(last);
        }
        sending.join().unwrap();
    }
}
