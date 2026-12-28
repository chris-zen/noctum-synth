//! The delay and the reverb after the voice.
//!
//! Both add to the voice and never take from it, so with their mixes at 0 the
//! output is that of the voice alone. Their memory is part of the engine's, and
//! neither allocates nor clears it on the audio thread.

use noctum_core::dsp::{
    effects::{DampedFeedbackDelay, DampedFeedbackDelaySettings, FdnReverb, ReverbSettings},
    parameter_smoother::ParameterSmoother,
};

use crate::{CONTROL_PERIOD, macros::DELAY_SECONDS};

/// Most samples that one effect processes before the next.
const MAX_RUN: usize = CONTROL_PERIOD;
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

/// Which effects are on.
#[derive(Clone, Copy)]
struct Switches {
    delay: bool,
    reverb: bool,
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

    /// Takes the voice in `left` and leaves there and in `right`, which is as long, the
    /// voice with the effects. Both are the voice as it is with the effects off, or
    /// with nothing in them and nothing going in. `ceiling` is the level that
    /// neither side passes otherwise.
    pub fn process(
        &mut self,
        mut left: &mut [f32],
        mut right: &mut [f32],
        memory: &mut [f32],
        ceiling: f32,
    ) {
        while !left.is_empty() {
            let is_on = Switches {
                delay: is_open(&self.delay_mix),
                reverb: is_open(&self.reverb_mix),
            };
            // Forgotten at once, so that one turned on again starts empty.
            if !is_on.delay && self.delay_used {
                self.delay.clear();
                self.delay_used = false;
            }
            if !is_on.reverb && self.reverb_used {
                self.reverb.clear();
                self.reverb_used = false;
            }
            let idle = if !(is_on.delay || is_on.reverb) {
                left.len()
            } else if self.ringing {
                0
            } else {
                left.iter().take_while(|sample| **sample == 0.0).count()
            };
            let samples = if idle > 0 {
                self.delay_mix.snap(self.delay_mix.target());
                self.reverb_mix.snap(self.reverb_mix.target());
                self.ringing = false;
                right[..idle].copy_from_slice(&left[..idle]);
                idle
            } else {
                let samples = self.longest_run(is_on, left.len());
                let sides = [&mut left[..samples], &mut right[..samples]];
                self.process_run(sides, memory, ceiling, is_on);
                samples
            };
            left = &mut left[samples..];
            right = &mut right[samples..];
        }
    }

    /// Samples, of at most `samples` and [`MAX_RUN`], before a mix closes or all has
    /// died away.
    fn longest_run(&self, is_on: Switches, samples: usize) -> usize {
        let until_silent = self.quiet_limit(is_on).saturating_sub(self.quiet);
        let mut samples = samples.min(MAX_RUN).min(until_silent.max(1) as usize);
        for (mix, is_on) in [
            (&self.delay_mix, is_on.delay),
            (&self.reverb_mix, is_on.reverb),
        ] {
            if is_on && mix.target() <= 0.0 {
                let mut ahead = *mix;
                let closes_after = (1..samples).find(|_| ahead.render_audio() <= 0.0);
                samples = closes_after.unwrap_or(samples);
            }
        }
        samples
    }

    /// Frames without any sound after which none is to come.
    fn quiet_limit(&self, is_on: Switches) -> u32 {
        let delay = if is_on.delay {
            self.delay_settings.delay_samples
        } else {
            0.0
        };
        (delay + SILENT_SECONDS * self.sample_rate) as u32 + 1
    }

    /// Processes as many samples as [`Self::longest_run`] allows.
    #[inline(never)]
    fn process_run(
        &mut self,
        [left, right]: [&mut [f32]; 2],
        memory: &mut [f32],
        ceiling: f32,
        is_on: Switches,
    ) {
        self.ringing = true;
        let samples = left.len();
        let (delay_memory, reverb_memory) = memory.split_at_mut(self.delay_len.min(memory.len()));
        let mut dry = [0.0; MAX_RUN];
        let dry = &mut dry[..samples];
        dry.copy_from_slice(left);

        let mut echoes = [0.0; MAX_RUN];
        let echoes = &mut echoes[..samples];
        if is_on.delay {
            self.delay_used = true;
            let mut fed = [0.0; MAX_RUN];
            for (fed, dry) in fed.iter_mut().zip(&*dry) {
                *fed = dry * DELAY_LEVEL;
            }
            self.delay.render(
                &fed[..samples],
                echoes,
                delay_memory,
                self.delay_settings,
                self.sample_rate,
            );
            for (left, echo) in left.iter_mut().zip(&mut *echoes) {
                *echo /= DELAY_LEVEL;
                *left += self.delay_mix.render_audio() * *echo;
            }
        }
        right.copy_from_slice(left);

        let mut wet = [[0.0; MAX_RUN]; 2];
        let [wet_left, wet_right] = &mut wet;
        if is_on.reverb {
            self.reverb_used = true;
            self.reverb.render(
                left,
                [&mut wet_left[..samples], &mut wet_right[..samples]],
                reverb_memory,
                self.reverb_settings,
                self.sample_rate,
            );
            let sides = left.iter_mut().zip(right.iter_mut());
            for ((left, right), wet) in sides.zip(wet_left.iter().zip(&*wet_right)) {
                let mix = self.reverb_mix.render_audio();
                *left += mix * REVERB_GAIN * wet.0;
                *right += mix * REVERB_GAIN * wet.1;
            }
        }

        let heard = echoes.iter().zip(wet_left.iter().zip(&*wet_right));
        for (dry, (echo, wet)) in dry.iter().zip(heard) {
            let is_quiet = *dry == 0.0
                && echo.abs() < SILENCE
                && wet.0.abs() < SILENCE
                && wet.1.abs() < SILENCE;
            self.quiet = if is_quiet { self.quiet + 1 } else { 0 };
        }
        if self.quiet >= self.quiet_limit(is_on) {
            self.clear();
        }
        for side in [left, right] {
            for sample in side {
                *sample = limit(*sample, ceiling);
            }
        }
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

/// Whether anything passes an effect's mix now or is about to.
fn is_open(mix: &ParameterSmoother) -> bool {
    mix.target() > 0.0 || mix.value() > 0.0
}

/// Passes a sample below [`KNEE`] and rounds one above it off under `ceiling`.
#[inline]
pub(crate) fn limit(sample: f32, ceiling: f32) -> f32 {
    let magnitude = sample.abs();
    if magnitude <= KNEE {
        return sample;
    }
    let room = ceiling - KNEE;
    (ceiling - room / (1.0 + (magnitude - KNEE) / room)).copysign(sample)
}
