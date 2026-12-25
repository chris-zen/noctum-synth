//! Waveguide string: a delay line one period long, with a damping lowpass and
//! allpasses for stiffness in its loop (Karplus-Strong, extended).

use synth_core::math::F32;

use crate::chimera::{Excitation, Patch, ring_time, soft_clip};

const LENGTH: usize = 4096;
const STAGES: usize = 4;

pub(super) struct WaveguideString {
    sample_rate: f32,
    line: [f32; LENGTH],
    position: usize,
    delay: f32,
    lowpass: f32,
    lowpass_coefficient: f32,
    stiffness: f32,
    allpass: [f32; STAGES],
    feedback: f32,
}

impl WaveguideString {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            line: [0.0; LENGTH],
            position: 0,
            delay: 100.0,
            lowpass: 0.0,
            lowpass_coefficient: 0.0,
            stiffness: 0.0,
            allpass: [0.0; STAGES],
            feedback: 0.0,
        }
    }

    pub(super) fn update(&mut self, patch: &Patch, frequency: f32, released: bool) {
        let period = self.sample_rate / frequency;
        let omega = core::f32::consts::TAU / period;
        let (sin, cos) = (F32(omega).sin().0, F32(omega).cos().0);

        let brightness = patch.brightness.clamp(0.0, 1.0);
        let cutoff =
            (frequency * F32(1.0 + 7.0 * brightness).exp2().0).min(0.45 * self.sample_rate);
        let a = F32(-core::f32::consts::TAU * cutoff / self.sample_rate)
            .exp()
            .0;
        self.lowpass_coefficient = a;
        let lowpass_gain = (1.0 - a) / F32(1.0 - 2.0 * a * cos + a * a).sqrt().0;
        let lowpass_delay = libm::atan2f(a * sin, 1.0 - a * cos) / omega;

        // The allpasses may take half a period at most.
        let room = (period / (2.0 * STAGES as f32)).max(1.0);
        let limit = (room - 1.0) / (room + 1.0);
        let c = -(0.9 * patch.structure.clamp(0.0, 1.0)).min(limit);
        self.stiffness = c;
        let allpass_delay = 1.0 - 2.0 * libm::atan2f(c * sin, 1.0 + c * cos) / omega;

        self.delay = (period - lowpass_delay - STAGES as f32 * allpass_delay)
            .clamp(2.0, (LENGTH - 3) as f32);

        // Make up the lowpass loss at the fundamental, so it rings as asked.
        let ring = ring_time(patch.damping, released);
        let per_period = F32(10.0).powf(F32(-3.0 / (frequency * ring))).0;
        self.feedback = (per_period / lowpass_gain).min(0.999_95);
    }

    pub(super) fn next(&mut self, excitation: Excitation) -> f32 {
        let loss = (1.0 - self.feedback).max(0.001);
        let held_gain = if excitation.periodic {
            2.0 * loss
        } else {
            F32(loss).sqrt().0
        };
        let input = 0.7 * (excitation.burst + held_gain * excitation.held);

        let mut looped = self.read();
        self.lowpass += (1.0 - self.lowpass_coefficient) * (looped - self.lowpass);
        looped = self.lowpass;
        for state in &mut self.allpass {
            let output = self.stiffness * looped + *state;
            *state = looped - self.stiffness * output;
            looped = output;
        }

        let sample = soft_clip(input + self.feedback * looped);
        self.line[self.position] = sample;
        self.position = (self.position + 1) % LENGTH;
        sample
    }

    /// The sample `delay` samples ago, by Hermite interpolation.
    fn read(&self) -> f32 {
        let whole = self.delay as usize;
        let t = self.delay - whole as f32;
        let at = |age: usize| self.line[(self.position + LENGTH - age) % LENGTH];
        let (y0, y1, y2, y3) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }
}
