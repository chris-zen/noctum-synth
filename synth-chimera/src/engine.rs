//! The instrument: notes and parameters in, audio out.

use core::fmt;

use synth_core::{
    ControlMessage, KeyMode, create_render_context,
    dsp::{SOFT_LIMIT_CEILING, parameter_smoother::ParameterSmoother},
    voice::{KeyGlide, NotePlayer, PlayerSettings, UnisonSettings, UnisonVoicing, VoicePool},
};
use synth_placement::audio_rate;

use crate::{
    global_param::GlobalParam,
    param::ParamId,
    patch::{Patch, PlayPatch},
    voice::{Voice, VoiceBlock},
};

/// Samples between updates of the macros, which are smoothed in between.
pub const CONTROL_PERIOD: usize = 32;
/// The lowest sample rate [`SynthEngine::new`] takes, in hertz.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;

/// Voices that play a note: the instrument is mono.
const VOICES: usize = 1;
/// Blocks in the pool. The lanes beyond [`VOICES`] never play.
const PACKS: usize = 1;
/// How far the pitch wheel bends, either way.
const BEND_SEMITONES: f32 = 2.0;
const VOLUME_SMOOTHING_SECONDS: f32 = 0.005;
/// Brings the loudest voice just below full scale.
const OUTPUT_GAIN: f32 = 0.96 / SOFT_LIMIT_CEILING;

/// Samples of delay memory that [`SynthEngine::new`] needs at `sample_rate`:
/// 53 kB of `f32` at 48 kHz.
pub fn delay_memory_len(sample_rate: f32) -> usize {
    VOICES * Voice::memory_len(sample_rate)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineInitError {
    /// Not a finite number of at least [`MIN_SAMPLE_RATE`].
    InvalidSampleRate(f32),
    /// Less than [`delay_memory_len`].
    ShortDelayMemory { needed: usize, given: usize },
}

impl fmt::Display for EngineInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate(rate) => write!(f, "invalid sample rate {rate} Hz"),
            Self::ShortDelayMemory { needed, given } => {
                write!(f, "delay memory of {given} samples, {needed} needed")
            }
        }
    }
}

impl core::error::Error for EngineInitError {}

/// The mono synth, on delay memory that the host provides.
///
/// Nothing in it allocates. Control and rendering take `&mut self`, so they run
/// on one thread: a host sends its messages through a queue of its own and
/// applies them on the audio thread between calls of
/// [`Self::process_interleaved`].
pub struct SynthEngine<Memory> {
    memory: Memory,
    memory_per_voice: usize,
    pool: VoicePool<VoiceBlock, PACKS>,
    player: NotePlayer<PACKS, 0>,
    patch: Patch,
    volume: ParameterSmoother,
}

impl<Memory: AsMut<[f32]>> SynthEngine<Memory> {
    /// An engine with the default patch. `memory` may hold anything, and more
    /// than [`delay_memory_len`] samples of it are not used.
    pub fn new(sample_rate: f32, mut memory: Memory) -> Result<Self, EngineInitError> {
        if !(sample_rate.is_finite() && sample_rate >= MIN_SAMPLE_RATE) {
            return Err(EngineInitError::InvalidSampleRate(sample_rate));
        }
        let (needed, given) = (delay_memory_len(sample_rate), memory.as_mut().len());
        if given < needed {
            return Err(EngineInitError::ShortDelayMemory { needed, given });
        }
        let mut pool = VoicePool::new(sample_rate);
        pool.set_control_divisor(CONTROL_PERIOD as u32);
        let mut player = NotePlayer::new();
        player.settings = PlayerSettings {
            key_mode: KeyMode::LastRetrigger,
            unison: UnisonSettings {
                enabled: true,
                voicing: UnisonVoicing::Stack(VOICES),
                detune_cents: 0.0,
            },
            ..PlayerSettings::default()
        };
        Ok(Self {
            memory,
            memory_per_voice: Voice::memory_len(sample_rate),
            pool,
            player,
            patch: Patch::default(),
            volume: ParameterSmoother::new(1.0, sample_rate, VOLUME_SMOOTHING_SECONDS),
        })
    }

    /// Applies a message at once. Numbers the instrument does not have, NaN
    /// values, and messages for parts it does not have yet (modulation, the
    /// other wheels, clock) are ignored. There is one layer, so any target means it.
    pub fn handle_control(&mut self, message: impl Into<ControlMessage>) {
        let message = message.into();
        if message.carries_nan() {
            return;
        }
        match message {
            ControlMessage::SetParam { param, value, .. } => {
                if let Some(id) = ParamId::from_index(param) {
                    self.set_param(id, value);
                }
            }
            ControlMessage::SetGlobalParam { param, value } => {
                match GlobalParam::from_index(param, value) {
                    Some(GlobalParam::MasterVolume(volume)) => self.volume.set_target(volume),
                    None => {}
                }
            }
            ControlMessage::NoteOn { note, velocity } => self.note_on(note, velocity),
            ControlMessage::NoteOff { note } => self.note_off(note),
            ControlMessage::AllNotesOff => self.player.all_notes_off(&mut self.pool),
            ControlMessage::SustainPedal { pressed } => {
                self.player.set_sustain_pedal(&mut self.pool, pressed);
            }
            ControlMessage::PitchBend { value } => self.pitch_bend(value),
            ControlMessage::SetUnisonChord { .. }
            | ControlMessage::SetModulation { .. }
            | ControlMessage::SetModulationSource { .. }
            | ControlMessage::SetModulationDestination { .. }
            | ControlMessage::SetModulationAmount { .. }
            | ControlMessage::SetEditLayer(_)
            | ControlMessage::MidiRealtime(_)
            | ControlMessage::ModWheel { .. }
            | ControlMessage::Pressure { .. }
            | ControlMessage::ControlChange { .. }
            | ControlMessage::EditPattern { .. }
            | ControlMessage::RunSequencer { .. }
            | ControlMessage::RecordPattern { .. } => {}
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.player.note_on(&mut self.pool, note, velocity);
    }

    pub fn note_off(&mut self, note: u8) {
        self.player.note_off(&mut self.pool, note);
    }

    /// Bends the pitch by up to two semitones, from -1 to 1.
    pub fn pitch_bend(&mut self, amount: f32) {
        let semitones = BEND_SEMITONES * amount.clamp(-1.0, 1.0);
        for block in self.pool.blocks_mut() {
            block.set_pitch_bend(semitones);
        }
    }

    /// Sets one parameter; a note that sounds glides to it.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        self.patch.set_param(id, value);
        self.send_patch();
    }

    /// Changes the whole sound; a note that sounds fades to it.
    pub fn apply_patch(&mut self, patch: &Patch) {
        self.patch = patch.validated();
        self.send_patch();
    }

    /// The sound as edited so far.
    pub const fn patch(&self) -> &Patch {
        &self.patch
    }

    /// Whether a note still sounds. If not, the output is exactly silent.
    pub fn is_sounding(&self) -> bool {
        self.player.active_voice_count(&self.pool) > 0
    }

    /// Fills `buffer` with frames of `channels` equal samples, within ±1.
    /// Samples after the last whole frame are set to silence.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        if channels == 0 {
            buffer.fill(0.0);
            return;
        }
        let ctx = &mut create_render_context!();
        let memory = self.memory.as_mut();
        let [block] = self.pool.blocks_mut();
        let mut frames = buffer.chunks_exact_mut(channels);
        for frame in &mut frames {
            let voices = block.render(memory, self.memory_per_voice, ctx);
            frame.fill(OUTPUT_GAIN * self.volume.render_audio() * voices);
        }
        frames.into_remainder().fill(0.0);
    }

    fn send_patch(&mut self) {
        let PlayPatch { glide, legato, .. } = self.patch.play;
        let settings = &mut self.player.settings;
        (settings.key_mode, settings.glide) = match (legato, glide > 0.0) {
            (false, false) => (KeyMode::LastRetrigger, KeyGlide::Off),
            (false, true) => (KeyMode::LastRetrigger, KeyGlide::Always),
            (true, false) => (KeyMode::Last, KeyGlide::Off),
            (true, true) => (KeyMode::Last, KeyGlide::Legato),
        };
        for block in self.pool.blocks_mut() {
            block.set_patch(&self.patch);
        }
    }
}
