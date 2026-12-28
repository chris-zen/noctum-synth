//! The voices as the shared [`VoicePool`] and [`NotePlayer`] see them.
//!
//! [`VoicePool`]: synth_core::voice::VoicePool
//! [`NotePlayer`]: synth_core::voice::NotePlayer

use synth_core::{
    VOICES_PER_BLOCK,
    voice::{
        NoteStart, PoolBlock, UnisonLanes, VoiceLanes, VoicesArrayOf, block_layout::voice_index,
    },
};
use synth_placement::audio_rate;

use crate::{CONTROL_PERIOD, patch::Patch, voice::Voice};

/// One scalar voice per lane.
pub(crate) struct VoiceBlock {
    sample_rate: f32,
    voices: VoicesArrayOf<Voice>,
    /// Where each voice goes when they are spread, from -1, right, to 1, left.
    pan_positions: VoicesArrayOf<f32>,
}

impl VoiceBlock {
    pub(crate) fn set_patch(&mut self, patch: &Patch) {
        for voice in &mut self.voices {
            voice.set_patch(patch);
        }
    }

    /// Sets the tempo in beats per minute.
    pub(crate) fn set_tempo(&mut self, bpm: f32) {
        for voice in &mut self.voices {
            voice.set_tempo(bpm);
        }
    }

    pub(crate) fn set_pitch_bend(&mut self, semitones: f32) {
        for voice in &mut self.voices {
            voice.set_pitch_bend(semitones);
        }
    }

    pub(crate) fn set_mod_wheel(&mut self, amount: f32) {
        for voice in &mut self.voices {
            voice.set_mod_wheel(amount);
        }
    }

    /// How often the first voice has computed its coefficients.
    #[cfg(test)]
    pub(crate) fn applies(&self) -> u32 {
        self.voices[0].applies
    }

    pub(crate) fn cut(&mut self) {
        for voice in &mut self.voices {
            voice.cut();
        }
    }

    pub(crate) fn set_pressure(&mut self, amount: f32) {
        for voice in &mut self.voices {
            voice.set_pressure(amount);
        }
    }

    /// Renders the first voices, as many as `memory` has room for, and adds them
    /// to `output`.
    #[audio_rate]
    pub(crate) fn render(
        &mut self,
        output: &mut [f32],
        memory: &mut [f32],
        memory_per_voice: usize,
    ) {
        let memories = memory.chunks_exact_mut(memory_per_voice);
        for (voice, memory) in self.voices.iter_mut().zip(memories) {
            voice.render(output, memory);
        }
    }

    /// As [`Self::render`], and adds to `side` what of each voice goes to the
    /// left and not to the right, for a `spread` from 0 to 1. At most
    /// [`CONTROL_PERIOD`] samples.
    pub(crate) fn render_spread(
        &mut self,
        mid: &mut [f32],
        side: &mut [f32],
        spread: f32,
        memory: &mut [f32],
        memory_per_voice: usize,
    ) {
        let memories = memory.chunks_exact_mut(memory_per_voice);
        let voices = self.voices.iter_mut().zip(self.pan_positions);
        for ((voice, position), memory) in voices.zip(memories) {
            if voice.is_silent() {
                voice.render(mid, memory);
                continue;
            }
            let mut own = [0.0; CONTROL_PERIOD];
            let own = &mut own[..mid.len()];
            voice.render(own, memory);
            for ((mid, side), own) in mid.iter_mut().zip(side.iter_mut()).zip(own) {
                *mid += *own;
                *side += spread * position * *own;
            }
        }
    }
}

impl PoolBlock for VoiceBlock {
    fn new_in_pool(sample_rate: f32, block_index: usize) -> Self {
        Self {
            sample_rate,
            voices: core::array::from_fn(|lane| {
                Voice::new(sample_rate, voice_index(block_index, lane))
            }),
            pan_positions: [0.0; VOICES_PER_BLOCK],
        }
    }

    /// A new voice has the default sound already.
    fn load_default_sound(&mut self) {}

    fn set_control_rate(&mut self, control_rate: f32) {
        let samples = (self.sample_rate / control_rate + 0.5) as u32;
        for voice in &mut self.voices {
            voice.set_control_period(samples);
        }
    }

    fn set_pan_positions(&mut self, positions: VoicesArrayOf<f32>) {
        self.pan_positions = positions;
    }
}

/// Every way to start a note is a strike: a resonator that rings is not faded out
/// first, so no note ever waits.
impl VoiceLanes for VoiceBlock {
    fn active_note(&self, lane: usize) -> Option<u8> {
        self.voices[lane].active_note()
    }

    fn is_silent(&self, lane: usize) -> bool {
        self.voices[lane].is_silent()
    }

    fn is_released(&self, lane: usize) -> bool {
        self.voices[lane].active_note().is_none()
    }

    fn has_pending(&self, _: usize) -> bool {
        false
    }

    fn start(&mut self, lane: usize, note: NoteStart) {
        self.voices[lane].strike(note);
    }

    fn retrigger(&mut self, lane: usize, note: NoteStart) {
        self.voices[lane].strike(note);
    }

    fn steal(&mut self, lane: usize, note: NoteStart) {
        self.voices[lane].strike(note);
    }

    fn release(&mut self, lane: usize) {
        self.voices[lane].release();
    }
}

impl UnisonLanes for VoiceBlock {
    /// Velocity is that of the strike, so a retuned note keeps it.
    fn retune(&mut self, lane: usize, note: u8, _: f32, tuning_cents: f32, glide: bool) {
        self.voices[lane].retune(note, tuning_cents, glide);
    }

    fn set_tuning_cents(&mut self, tuning_cents: VoicesArrayOf<f32>) {
        for (voice, cents) in self.voices.iter_mut().zip(tuning_cents) {
            voice.set_tuning_cents(cents);
        }
    }
}
