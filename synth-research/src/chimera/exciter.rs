use synth_core::{
    create_render_context,
    dsp::{
        WhiteNoise,
        oscillator::analog_oscillator::{AnalogOscillator, Waveform},
    },
    math::{F32, WideF32, vector::Vectorised},
};

use crate::chimera::{Excitation, Patch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExciterKind {
    Saw,
    Noise,
}

pub(super) struct Exciter {
    sample_rate: f32,
    kind: ExciterKind,
    oscillator: AnalogOscillator<1>,
    noise: WhiteNoise<1>,
    /// Chance of a dust grain per sample, and its gain.
    density: f32,
    grain_gain: f32,
    lowpass: f32,
    lowpass_coefficient: f32,
    attack_step: f32,
    decay: f32,
    release: f32,
    sustain: f32,
    velocity: f32,
    attack: f32,
    burst: f32,
    held: f32,
    gate: bool,
}

impl Exciter {
    pub(super) fn new(sample_rate: f32) -> Self {
        let mut oscillator = AnalogOscillator::new(sample_rate);
        oscillator.set_waveform(Waveform::SawTri);
        Self {
            sample_rate,
            kind: ExciterKind::Noise,
            oscillator,
            noise: WhiteNoise::new_seeded(0, 0),
            density: 1.0,
            grain_gain: 1.0,
            lowpass: 0.0,
            lowpass_coefficient: 0.0,
            attack_step: 1.0,
            decay: 0.0,
            release: 0.0,
            sustain: 0.0,
            velocity: 1.0,
            attack: 0.0,
            burst: 0.0,
            held: 0.0,
            gate: false,
        }
    }

    pub(super) fn update(&mut self, patch: &Patch, frequency: f32) {
        self.kind = patch.exciter;
        let shape = patch.shape.clamp(0.0, 1.0);
        let contour = patch.contour.clamp(0.0, 1.0);

        self.oscillator
            .set_frequency(Vectorised::<WideF32, 1>::splat(frequency));
        self.oscillator.set_shape(shape);
        self.oscillator
            .update_control(&mut create_render_context!());

        let events = 200.0 * F32(self.sample_rate / 200.0).powf(F32(shape)).0;
        self.density = (events / self.sample_rate).min(1.0);
        self.grain_gain = F32(1.0 / self.density).sqrt().0.min(6.0);

        let cutoff = 100.0 * F32(180.0).powf(F32(patch.colour.clamp(0.0, 1.0))).0;
        self.lowpass_coefficient = self.decay_over(1.0 / (core::f32::consts::TAU * cutoff));

        let attack = 0.0005 + 0.15 * contour * contour * contour;
        self.attack_step = 1.0 / (attack * self.sample_rate);
        // At least most of a period, so a short burst still fills a low string.
        let burst = (0.0015 * F32(100.0).powf(F32(contour)).0).max(0.7 / frequency);
        self.decay = self.decay_over(burst);
        self.release = self.decay_over(0.05);
        self.sustain = ((contour - 0.5) * 2.0).max(0.0);
    }

    pub(super) fn trigger(&mut self, velocity: f32) {
        self.velocity = velocity.clamp(0.0, 1.0);
        self.attack = 0.0;
        self.burst = 1.0;
        self.gate = true;
    }

    pub(super) fn release(&mut self) {
        self.gate = false;
    }

    pub(super) fn next(&mut self) -> Excitation {
        let source = match self.kind {
            ExciterKind::Saw => self
                .oscillator
                .render_audio(&mut create_render_context!())
                .output
                .lane(0),
            ExciterKind::Noise => {
                let random = self.noise.render_audio();
                if (random.lane(0) + 1.0) * 0.5 <= self.density {
                    2.0 * random.lane(1) * self.grain_gain
                } else {
                    0.0
                }
            }
        };
        self.lowpass += (1.0 - self.lowpass_coefficient) * (source - self.lowpass);

        self.attack = (self.attack + self.attack_step).min(1.0);
        self.burst *= self.decay;
        let target = if self.gate { self.sustain } else { 0.0 };
        let approach = if self.gate { self.decay } else { self.release };
        self.held = target + (self.held - target) * approach;

        let level = self.lowpass * self.velocity;
        Excitation {
            burst: level * self.attack * self.burst * (1.0 - self.sustain),
            held: level * self.attack * self.held,
            periodic: self.kind == ExciterKind::Saw,
        }
    }

    /// Per-sample factor of an exponential with time constant `seconds`.
    fn decay_over(&self, seconds: f32) -> f32 {
        F32(-1.0 / (seconds * self.sample_rate)).exp().0
    }
}
