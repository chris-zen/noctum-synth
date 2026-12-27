//! Generic post-voice effect blocks.
//!
//! Each block processes one stereo frame at a time and takes its settings as
//! plain values on every call: delay lengths in samples or milliseconds, rates
//! in hertz, gains and filter coefficients. How a front panel's knobs map to
//! those values, and which blocks an instrument offers, belong to the
//! instrument.
//!
//! Blocks that need delay memory borrow it on every call, so one memory pool
//! can be shared by whichever block is active. [`DelayLineState`] tracks how
//! much of that memory the current block has written, which makes older
//! samples read as silence without clearing the memory on the audio thread.

mod delay;
mod delay_line;
mod high_pass;
mod phaser;
mod reverb;
mod ring_mod;
mod saturator;
mod swept_delay;

pub use delay::{
    DampedFeedbackDelay, DampedFeedbackDelaySettings, MonoFeedbackDelay, StereoFeedbackDelay,
    StereoFeedbackDelaySettings,
};
pub use delay_line::{
    DelayLine, DelayLineState, DelayTimeCrossfade, DelayTimeGlide, MIN_BUFFER_SAMPLES,
    MIN_DELAY_SAMPLES, split_stereo,
};
pub use high_pass::StereoHighPass;
pub use phaser::{StereoPhaser, StereoPhaserSettings};
pub use reverb::{
    ConvolutionReverb, FdnReverb, HallReverb, ImpulseResponse, NoiseImpulse, PlateReverb,
    ReverbAlgorithm, ReverbSettings, SchroederReverb, SchroederSettings, SelectableReverb,
    SpringReverb,
};
pub use ring_mod::RingModulator;
pub use saturator::Saturator;
pub use swept_delay::{SweptDelay, SweptDelaySettings};

use crate::math::{F32, TAU};

/// Blends `dry` toward `wet`: 0 is dry only, 1 is wet only.
#[inline]
pub fn crossfade(dry: f32, wet: f32, amount: f32) -> f32 {
    dry + (wet - dry) * amount.clamp(0.0, 1.0)
}

/// Gains `(dry, wet)` of an equal-power crossfade: 0 is dry only, 1 is wet
/// only. The two follow a quarter circle, so their squares sum to one and a
/// pair of unrelated signals keeps its level all the way across.
#[inline]
pub fn equal_power_gains(amount: f32) -> (f32, f32) {
    // The ends are exact whichever sine approximation is built in.
    if amount <= 0.0 {
        return (1.0, 0.0);
    }
    if amount >= 1.0 {
        return (0.0, 1.0);
    }
    let (wet, dry) = F32(amount * TAU * 0.25).sin_cos();
    (dry.as_f32(), wet.as_f32())
}

/// Coefficient of the one-pole low-pass `y += (x - y) * coefficient` whose
/// corner is `cutoff_hz`. The cutoff is clamped to 0.45 × the sample rate.
pub fn one_pole_coefficient(cutoff_hz: f32, sample_rate: f32) -> f32 {
    let sample_rate = sample_rate.max(1.0);
    let cutoff_hz = cutoff_hz.clamp(0.0, sample_rate * 0.45);
    1.0 - F32(-TAU * cutoff_hz / sample_rate).exp().as_f32()
}

/// A [`one_pole_coefficient`] recomputed only when its cutoff or the sample
/// rate changes, so a block can take hertz on every call without an
/// exponential per sample.
#[derive(Clone, Copy, Debug, Default)]
struct CachedOnePole {
    key: [u32; 2],
    coefficient: f32,
}

impl CachedOnePole {
    fn coefficient(&mut self, cutoff_hz: f32, sample_rate: f32) -> f32 {
        let key = [cutoff_hz.to_bits(), sample_rate.to_bits()];
        if self.key != key {
            self.key = key;
            self.coefficient = one_pole_coefficient(cutoff_hz, sample_rate);
        }
        self.coefficient
    }
}

/// A square root recomputed only when its argument changes, for the gains
/// derived from a feedback amount that rarely moves.
#[derive(Clone, Copy, Debug, Default)]
struct CachedSqrt {
    cached: Option<(f32, f32)>,
}

impl CachedSqrt {
    fn sqrt(&mut self, value: f32) -> f32 {
        match self.cached {
            Some((argument, root)) if argument == value => root,
            _ => {
                let root = F32(value).sqrt().as_f32();
                self.cached = Some((value, root));
                root
            }
        }
    }
}

fn advance_phase(phase: f32, frequency: f32, sample_rate: f32) -> f32 {
    wrap01(phase + frequency.max(0.0) / sample_rate.max(1.0))
}

fn wrap01(value: f32) -> f32 {
    value - F32(value).floor().as_f32()
}

fn sine(phase: f32) -> f32 {
    F32(TAU * phase).sin().as_f32()
}

fn smoothstep(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

fn soft_clip(input: f32, gain: f32) -> f32 {
    F32(input * gain).tanh().as_f32()
}

#[cfg(test)]
mod tests {
    use crate::dsp::effects::equal_power_gains;

    #[test]
    fn equal_power_gains_keep_the_power_and_end_exactly() {
        assert_eq!(equal_power_gains(0.0), (1.0, 0.0));
        assert_eq!(equal_power_gains(1.0), (0.0, 1.0));
        for step in 1..20 {
            let (dry, wet) = equal_power_gains(step as f32 / 20.0);
            let power = dry * dry + wet * wet;
            assert!((power - 1.0).abs() < 0.01, "step {step}: power {power}");
        }
    }
}
