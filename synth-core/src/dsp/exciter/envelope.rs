//! How hard and how long an exciter drives a resonator.

use synth_placement::{audio_rate, control_rate};

use crate::dsp::{exciter::Drive, linear_ramp::LinearRamp};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExciterEnvelopeSettings {
    /// Time of the straight rise from silence.
    pub attack_seconds: f32,
    /// Time constant of the fall, of the burst and to the held level.
    pub decay_seconds: f32,
    /// Time constant of the held part's fall after release.
    pub release_seconds: f32,
    /// Level of the held part, from 0 to 1. The burst takes the rest.
    pub sustain: f32,
}

/// Renders the gains of the burst and held parts of one voice.
pub struct ExciterEnvelope {
    sample_rate: f32,
    attack_step: f32,
    decay: f32,
    release: f32,
    sustain: LinearRamp,
    velocity: f32,
    attack: f32,
    burst: f32,
    held: f32,
    gate: bool,
}

impl ExciterEnvelope {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            attack_step: 1.0,
            decay: 0.0,
            release: 0.0,
            sustain: LinearRamp::new(0.0),
            velocity: 0.0,
            attack: 0.0,
            burst: 0.0,
            held: 0.0,
            gate: false,
        }
    }

    /// Applies new settings. The sustain level moves over `ramp_samples`; the
    /// times only change how the gains go on from where they are.
    #[control_rate]
    pub fn set(&mut self, settings: &ExciterEnvelopeSettings, ramp_samples: u32) {
        self.attack_step = 1.0 / (settings.attack_seconds * self.sample_rate).max(1.0);
        self.decay = self.fall_per_sample(settings.decay_seconds);
        self.release = self.fall_per_sample(settings.release_seconds);
        self.sustain
            .set_target(settings.sustain.clamp(0.0, 1.0), ramp_samples);
    }

    /// Starts a note, from silence even if one still sounds.
    pub fn trigger(&mut self, velocity: f32) {
        self.velocity = velocity.clamp(0.0, 1.0);
        self.attack = 0.0;
        self.burst = 1.0;
        self.gate = true;
    }

    /// Ends the held part. A burst goes on.
    pub fn release(&mut self) {
        self.gate = false;
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> Drive {
        let sustain = self.sustain.next();
        self.attack = (self.attack + self.attack_step).min(1.0);
        self.burst *= self.decay;
        let (target, approach) = if self.gate {
            (sustain, self.decay)
        } else {
            (0.0, self.release)
        };
        self.held = target + (self.held - target) * approach;
        let level = self.velocity * self.attack;
        Drive {
            burst: level * self.burst * (1.0 - sustain),
            held: level * self.held,
        }
    }

    /// Factor per sample of an exponential with this time constant.
    fn fall_per_sample(&self, seconds: f32) -> f32 {
        libm::expf(-1.0 / (seconds * self.sample_rate).max(1e-3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: ExciterEnvelopeSettings = ExciterEnvelopeSettings {
        attack_seconds: 0.001,
        decay_seconds: 0.01,
        release_seconds: 0.05,
        sustain: 0.0,
    };

    #[test]
    fn a_burst_ends_by_itself_and_a_held_part_at_release() {
        for sample_rate in [44_100.0, 96_000.0] {
            let mut envelope = ExciterEnvelope::new(sample_rate);
            envelope.set(&SETTINGS, 0);
            envelope.trigger(1.0);
            assert!(after(&mut envelope, 0.002, sample_rate).burst > 0.7);
            assert!(after(&mut envelope, 0.2, sample_rate).burst < 1e-6);

            envelope.set(
                &ExciterEnvelopeSettings {
                    sustain: 1.0,
                    ..SETTINGS
                },
                0,
            );
            envelope.trigger(0.5);
            let drive = after(&mut envelope, 0.2, sample_rate);
            assert_eq!(drive.burst, 0.0);
            assert!((drive.held - 0.5).abs() < 1e-3);
            envelope.release();
            assert!(after(&mut envelope, 1.0, sample_rate).held < 1e-6);
        }
    }

    fn after(envelope: &mut ExciterEnvelope, seconds: f32, sample_rate: f32) -> Drive {
        let samples = (seconds * sample_rate) as usize;
        (0..samples)
            .map(|_| envelope.next())
            .last()
            .unwrap_or_default()
    }
}
