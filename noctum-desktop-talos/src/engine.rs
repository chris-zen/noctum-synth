//! The queues between the UI and MIDI threads and the engine on the audio thread.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use parking_lot::Mutex;
use rtrb::{PushError, RingBuffer};

use noctum_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    midi::clock::{MidiClockMode, MidiClockStatus, MidiRealtimeEvent},
    sequencer::{BankEdit, KeyEvent, PatternBank},
};
use noctum_desktop_core::{queue::push_waiting, sequencer::SequencerPlaybackStatus};
use noctum_talos::{GlobalParam, Kit, ParamId, Program, Synth, midi::ALL_SOUND_OFF};

const COMMAND_QUEUE_CAPACITY: usize = 256;
/// Changing patterns with more edits than this would fill much of the queue.
const MAX_PATTERN_EDITS: usize = COMMAND_QUEUE_CAPACITY / 2;
/// Enough for a window that is not drawn for a while.
const FEEDBACK_QUEUE_CAPACITY: usize = 1024;

/// What goes to the engine. A kit goes by value, so that the audio thread frees
/// nothing, and patterns come back as [`Feedback::UsedPatterns`].
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum EngineCommand {
    Control(ControlMessage),
    /// Another kit, under the patterns that play.
    Kit(Kit),
    /// A kit and its patterns, which have room for more: see [`PatternBank::reserve`].
    Program(Kit, Box<PatternBank>),
    /// A pad, hit with a velocity or let go.
    Pad(usize, Option<f32>),
}

/// Does `command` to the engine. Patterns that it is done with wait in it, see
/// [`Synth::take_used_patterns`].
pub(crate) fn apply_command<Memory: AsMut<[f32]>>(
    engine: &mut Synth<Memory, Box<PatternBank>>,
    command: EngineCommand,
) {
    match command {
        EngineCommand::Control(message) => engine.handle_control(message),
        EngineCommand::Kit(kit) => engine.set_kit(&kit),
        EngineCommand::Program(kit, patterns) => {
            engine.set_kit(&kit);
            engine.set_patterns(Some(patterns));
        }
        EngineCommand::Pad(voice, Some(velocity)) => engine.press(voice, velocity),
        EngineCommand::Pad(voice, None) => engine.release(voice),
    }
}

/// What the engine reports.
#[derive(Debug)]
pub enum Feedback {
    /// What it makes of the MIDI clock, when that changed.
    Clock(MidiClockStatus),
    /// What the sequencer does, when that changed.
    Playback(SequencerPlaybackStatus),
    /// A drum that was hit while patterns record.
    RecordedKey(KeyEvent),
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
    /// Plays another kit with other patterns. A running sequencer starts on them.
    pub fn play_program(&self, program: &Program) {
        let mut patterns = Box::new(program.patterns.clone());
        patterns.reserve();
        self.queue(EngineCommand::Program(program.kit, patterns), true);
    }

    /// Changes the kit alone. What sounds rings on, and a pattern plays on.
    pub fn play_kit(&self, kit: &Kit) {
        self.queue(EngineCommand::Kit(*kit), true);
    }

    pub fn set_param(&self, id: ParamId, value: f32) {
        self.send(ControlMessage::edit_param(id, value));
    }

    pub fn edit_pattern(&self, edit: BankEdit) {
        self.send(ControlMessage::EditPattern {
            target: LayerTarget::Edit,
            edit,
        });
    }

    /// Brings the patterns from `old` to `new`, and a running one plays on. Returns
    /// `false`, with nothing done, if that takes so many edits that playing the
    /// program again is better.
    pub fn change_patterns(&self, old: &PatternBank, new: &PatternBank) -> bool {
        let mut edits = Vec::new();
        old.edits_to(new, |edit| edits.push(edit));
        if edits.len() > MAX_PATTERN_EDITS {
            return false;
        }
        for edit in edits {
            self.edit_pattern(edit);
        }
        true
    }

    /// Has the drums that are hit recorded, which come back as
    /// [`Feedback::RecordedKey`].
    pub fn record_pattern(&self, recording: bool) {
        self.send(ControlMessage::RecordPattern {
            target: LayerTarget::Edit,
            recording,
        });
    }

    pub fn run_sequencer(&self, running: bool) {
        self.send(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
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

    /// Hits the voices that have this note.
    pub fn note_on(&self, note: u8, velocity: f32) {
        self.send(ControlMessage::NoteOn { note, velocity });
    }

    pub fn note_off(&self, note: u8) {
        self.send(ControlMessage::NoteOff { note });
    }

    /// Hits one voice, whatever its note is, or ends that with no velocity.
    pub fn pad(&self, voice: usize, velocity: Option<f32>) {
        self.queue(EngineCommand::Pad(voice, velocity), true);
    }

    /// Stops the pattern and cuts off all that sounds, echoes and reverb too.
    pub fn panic(&self) {
        self.send(ControlMessage::ControlChange {
            controller: ALL_SOUND_OFF,
            value: 0.0,
        });
    }

    /// Queues a message. A full queue drops the change of a parameter, but all else
    /// waits for room, so that no hit and no edit of a pattern is lost.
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use noctum_talos::{Kit, KitParam, ParamId};

    use crate::engine::{EngineBridge, EngineCommand};

    const DRIVE: ParamId = ParamId::Kit(KitParam::Drive);

    #[test]
    fn a_queue_that_nobody_reads_holds_nothing_up() {
        let bridge = EngineBridge::new();
        let started = Instant::now();
        drop(bridge.rebind());
        for round in 0..1_000_u32 {
            bridge.control.play_kit(&Kit::default());
            bridge.control.set_param(DRIVE, 0.5);
            bridge.control.note_on(48, 1.0);
            bridge.control.pad(1, Some(1.0));
            if round == 500 {
                bridge.control.panic();
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60));
    }

    /// A whole kit does not get lost behind knobs that were turned.
    #[test]
    fn a_kit_waits_for_a_slow_reader() {
        let bridge = EngineBridge::new();
        let mut audio = bridge.rebind();
        for step in 0..1_000 {
            bridge.control.set_param(DRIVE, step as f32 / 1_000.0);
        }
        let mut kit = Kit::default();
        kit.set_param(DRIVE, 0.9);
        let control = bridge.control.clone();
        let sending = std::thread::spawn(move || control.play_kit(&kit));
        let mut last = None;
        while last != Some(EngineCommand::Kit(kit)) {
            last = audio.commands.pop().ok().or(last);
        }
        sending.join().unwrap();
    }
}
