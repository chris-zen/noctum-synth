//! Lock-free bridge between the UI and MIDI threads and the audio thread.

use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
};

use parking_lot::Mutex;
use rtrb::{PushError, RingBuffer};

use synth_chimera::{GlobalParam, ParamId};
use synth_core::{
    ControlMessage,
    control::LayerTarget,
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    tempo::DEFAULT_TEMPO_BPM,
};
use synth_desktop_core::audio::AudioBlock;

const CONTROL_QUEUE_CAPACITY: usize = 256;
/// Enough for the meters between two frames of the UI at the smallest buffers.
const ANALYSIS_QUEUE_CAPACITY: usize = 512;

/// The audio thread's side of the bridge.
pub struct EngineAudio {
    pub control: rtrb::Consumer<ControlMessage>,
    pub analysis: rtrb::Producer<AudioBlock>,
    /// Callbacks that took longer than the audio they made.
    pub overruns: Arc<AtomicU64>,
    /// The tempo the engine runs at, in beats per minute, as the bits of an
    /// `f32`.
    pub tempo_bpm: Arc<AtomicU32>,
}

#[derive(Clone)]
pub struct EngineBridge {
    pub control: EngineControl,
    analysis: Arc<Mutex<rtrb::Consumer<AudioBlock>>>,
    overruns: Arc<AtomicU64>,
    tempo_bpm: Arc<AtomicU32>,
}

impl EngineBridge {
    /// Passes every captured block to `take`, oldest first.
    pub fn drain_audio_blocks(&self, mut take: impl FnMut(AudioBlock)) {
        let mut receiver = self.analysis.lock();
        while let Ok(block) = receiver.pop() {
            take(block);
        }
    }

    pub fn overruns(&self) -> u64 {
        self.overruns.load(Ordering::Relaxed)
    }

    /// The tempo the engine ran at in its last callback.
    pub fn tempo_bpm(&self) -> f32 {
        f32::from_bits(self.tempo_bpm.load(Ordering::Relaxed))
    }

    /// Replaces the queues for a new audio session.
    pub fn rebind(&self) -> EngineAudio {
        let (control_sender, control) = RingBuffer::new(CONTROL_QUEUE_CAPACITY);
        let (analysis, analysis_receiver) = RingBuffer::new(ANALYSIS_QUEUE_CAPACITY);
        *self.control.sender.lock() = control_sender;
        *self.analysis.lock() = analysis_receiver;
        EngineAudio {
            control,
            analysis,
            overruns: self.overruns.clone(),
            tempo_bpm: self.tempo_bpm.clone(),
        }
    }
}

pub fn create_engine_bridge() -> (EngineAudio, EngineBridge) {
    let (sender, _) = RingBuffer::new(1);
    let (_, analysis) = RingBuffer::new(1);
    let bridge = EngineBridge {
        control: EngineControl {
            sender: Arc::new(Mutex::new(sender)),
        },
        analysis: Arc::new(Mutex::new(analysis)),
        overruns: Arc::default(),
        tempo_bpm: Arc::new(AtomicU32::new(DEFAULT_TEMPO_BPM.to_bits())),
    };
    (bridge.rebind(), bridge)
}

/// Sends messages to the engine from any thread but the audio thread.
#[derive(Clone)]
pub struct EngineControl {
    sender: Arc<Mutex<rtrb::Producer<ControlMessage>>>,
}

impl EngineControl {
    pub fn set_param(&self, id: ParamId, value: f32) {
        self.send(ControlMessage::SetParam {
            target: LayerTarget::Edit,
            param: id.into(),
            value,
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

    /// From -1 to 1.
    pub fn pitch_bend(&self, value: f32) {
        self.send(ControlMessage::PitchBend { value });
    }

    /// From 0 to 1.
    pub fn mod_wheel(&self, value: f32) {
        self.send(ControlMessage::ModWheel { value });
    }

    /// Aftertouch, from 0 to 1.
    pub fn pressure(&self, value: f32) {
        self.send(ControlMessage::Pressure { value });
    }

    pub fn sustain_pedal(&self, pressed: bool) {
        self.send(ControlMessage::SustainPedal { pressed });
    }

    pub fn all_notes_off(&self) {
        self.send(ControlMessage::AllNotesOff);
    }

    /// All notes off, with the voice, the echoes and the reverb cut off too.
    pub fn all_sound_off(&self) {
        self.send(ControlMessage::ControlChange {
            controller: 120,
            value: 0.0,
        });
    }

    /// Lifts the pedal, brings the pitch wheel back to the middle and the mod
    /// wheel down, and lets go of the aftertouch.
    pub fn reset_controllers(&self) {
        self.sustain_pedal(false);
        self.pitch_bend(0.0);
        self.mod_wheel(0.0);
        self.pressure(0.0);
    }

    /// Lets go of all that is held: keys, pedal and wheels. For when the input
    /// that holds them may never let go.
    pub fn let_go(&self) {
        self.all_notes_off();
        self.reset_controllers();
    }

    /// Lets go of all that is held and cuts off all that sounds.
    pub fn panic(&self) {
        self.all_sound_off();
        self.reset_controllers();
    }

    /// Queues a message. A full queue drops a parameter change, but notes and
    /// the pedal wait for room, so that no note hangs, and so do the wheels and
    /// the aftertouch, which must come back to rest.
    pub(crate) fn send(&self, message: ControlMessage) {
        let reliable = !matches!(
            message,
            ControlMessage::SetParam { .. } | ControlMessage::SetGlobalParam { .. }
        );
        let mut pending = message;
        loop {
            let (result, abandoned) = {
                let mut sender = self.sender.lock();
                (sender.push(pending), sender.is_abandoned())
            };
            match result {
                // Nobody will make room if the audio session failed.
                Err(PushError::Full(message)) if reliable && !abandoned => {
                    pending = message;
                    // The lock is free here, so that a new audio session can
                    // replace a queue that nobody reads any more.
                    std::thread::yield_now();
                }
                _ => return,
            }
        }
    }
}
