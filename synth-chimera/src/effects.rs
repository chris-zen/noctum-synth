//! The delay and the reverb after the voice.
//!
//! Both add to the voice and never take from it, so with their mixes at 0 the
//! output is that of the voice alone. Their memory is part of the engine's, and
//! neither allocates nor clears it on the audio thread.

use synth_core::dsp::{
    effects::{DampedFeedbackDelay, DampedFeedbackDelaySettings, FdnReverb, ReverbSettings},
    parameter_smoother::ParameterSmoother,
};
use synth_placement::audio_rate;

use crate::macros::DELAY_SECONDS;

/// What [`FdnReverb<8>`] needs for its lines, with some room.
const REVERB_MEMORY_SECONDS: f32 = 0.4;
const MIX_SMOOTHING_SECONDS: f32 = 0.02;
/// Brings the reverberation of a held note, at full mix and a middle decay, to
/// about the level of the note.
const REVERB_GAIN: f32 = 2.0;
/// The delay line holds the voice at this level, which keeps its repeats clear
/// of the bounds of its memory.
const DELAY_LEVEL: f32 = 0.5;
/// Echoes and reverberation quieter than this, about -100 dB, have died away.
const SILENCE: f32 = 1e-5;
/// How long all must stay that quiet, on top of one delay time.
const SILENT_SECONDS: f32 = 0.25;
/// The level from which the sum of voice and effects is rounded off. A voice
/// alone hardly ever reaches it.
const KNEE: f32 = 1.5;

/// Samples of memory for the delay: its longest time and the two that
/// interpolation reads beyond it.
const fn delay_len(sample_rate: f32) -> usize {
    (DELAY_SECONDS.1 * sample_rate) as usize + 4
}

const fn reverb_len(sample_rate: f32) -> usize {
    (REVERB_MEMORY_SECONDS * sample_rate) as usize
}

/// Samples of memory that [`Effects::process`] is to be given.
pub(crate) const fn memory_len(sample_rate: f32) -> usize {
    delay_len(sample_rate) + reverb_len(sample_rate)
}

pub(crate) struct Effects {
    sample_rate: f32,
    delay_len: usize,
    delay: DampedFeedbackDelay,
    reverb: FdnReverb<8>,
    delay_mix: ParameterSmoother,
    reverb_mix: ParameterSmoother,
    delay_settings: DampedFeedbackDelaySettings,
    reverb_settings: ReverbSettings,
    delay_used: bool,
    reverb_used: bool,
    /// Whether anything may still come out of the delay or the reverb.
    ringing: bool,
    /// Frames for which nothing has come out, with nothing going in.
    quiet: u32,
}

impl Effects {
    /// Both off.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            delay_len: delay_len(sample_rate),
            delay: DampedFeedbackDelay::default(),
            reverb: FdnReverb::default(),
            delay_mix: ParameterSmoother::new(0.0, sample_rate, MIX_SMOOTHING_SECONDS),
            reverb_mix: ParameterSmoother::new(0.0, sample_rate, MIX_SMOOTHING_SECONDS),
            delay_settings: DampedFeedbackDelaySettings::default(),
            reverb_settings: ReverbSettings::default(),
            delay_used: false,
            reverb_used: false,
            ringing: false,
            quiet: 0,
        }
    }

    pub fn set_delay(&mut self, mix: f32, seconds: f32, feedback: f32, damping_hz: f32) {
        self.delay_mix.set_target(mix);
        self.delay_settings = DampedFeedbackDelaySettings {
            delay_samples: seconds * self.sample_rate,
            feedback,
            damping_hz,
        };
    }

    pub fn set_reverb(&mut self, mix: f32, decay_seconds: f32, damping_hz: f32) {
        self.reverb_mix.set_target(mix);
        self.reverb_settings = ReverbSettings {
            decay_seconds,
            damping_hz,
        };
    }

    /// Whether echoes or reverberation may still sound.
    pub const fn is_ringing(&self) -> bool {
        self.ringing
    }

    /// Adds the effects to one sample of the voice and returns left and right,
    /// or `None` when the output is the voice as it is: with both off, or with
    /// nothing in them and nothing going in. `ceiling` is the level that
    /// neither side passes.
    #[audio_rate]
    pub fn process(&mut self, dry: f32, memory: &mut [f32], ceiling: f32) -> Option<(f32, f32)> {
        let delay_on = self.delay_mix.target() > 0.0 || self.delay_mix.value() > 0.0;
        let reverb_on = self.reverb_mix.target() > 0.0 || self.reverb_mix.value() > 0.0;
        // Forgotten at once, so that one turned on again starts empty.
        if !delay_on && self.delay_used {
            self.delay.clear();
            self.delay_used = false;
        }
        if !reverb_on && self.reverb_used {
            self.reverb.clear();
            self.reverb_used = false;
        }
        if !(delay_on || reverb_on) || (!self.ringing && dry == 0.0) {
            self.delay_mix.snap(self.delay_mix.target());
            self.reverb_mix.snap(self.reverb_mix.target());
            self.ringing = false;
            return None;
        }
        self.ringing = true;
        let (delay_memory, reverb_memory) = memory.split_at_mut(self.delay_len.min(memory.len()));

        let mut echo = 0.0;
        let mut send = dry;
        if delay_on {
            self.delay_used = true;
            echo = self
                .delay
                .next(
                    dry * DELAY_LEVEL,
                    delay_memory,
                    self.delay_settings,
                    self.sample_rate,
                )
                .map_or(0.0, |echo| echo / DELAY_LEVEL);
            send += self.delay_mix.render_audio() * echo;
        }
        let (mut left, mut right) = (send, send);
        let mut wet = (0.0, 0.0);
        if reverb_on {
            self.reverb_used = true;
            wet = self
                .reverb
                .next(
                    send,
                    send,
                    reverb_memory,
                    self.reverb_settings,
                    self.sample_rate,
                )
                .unwrap_or_default();
            let mix = self.reverb_mix.render_audio();
            left += mix * REVERB_GAIN * wet.0;
            right += mix * REVERB_GAIN * wet.1;
        }

        if dry == 0.0 && echo.abs() < SILENCE && wet.0.abs() < SILENCE && wet.1.abs() < SILENCE {
            self.quiet += 1;
            let delay = if delay_on {
                self.delay_settings.delay_samples
            } else {
                0.0
            };
            if self.quiet as f32 > delay + SILENT_SECONDS * self.sample_rate {
                self.clear();
            }
        } else {
            self.quiet = 0;
        }
        Some((limit(left, ceiling), limit(right, ceiling)))
    }

    /// Forgets all that would still come out.
    pub fn clear(&mut self) {
        self.delay.clear();
        self.reverb.clear();
        self.delay_used = false;
        self.reverb_used = false;
        self.ringing = false;
        self.quiet = 0;
    }
}

/// Passes a sample below [`KNEE`] and rounds one above it off under `ceiling`.
#[inline]
fn limit(sample: f32, ceiling: f32) -> f32 {
    let magnitude = sample.abs();
    if magnitude <= KNEE {
        return sample;
    }
    let room = ceiling - KNEE;
    (ceiling - room / (1.0 + (magnitude - KNEE) / room)).copysign(sample)
}
