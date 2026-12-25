//! Modal body: a bank of decaying sine resonators, one per mode of the object.

use synth_core::math::F32;

use crate::chimera::{Excitation, Patch, ring_time};

const MODES: usize = 24;

/// Frequency ratios of the objects `structure` moves through, in order.
const OBJECTS: [[f32; MODES]; 4] = [
    // String.
    [
        1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0,
        17.0, 18.0, 19.0, 20.0, 21.0, 22.0, 23.0, 24.0,
    ],
    // Free bar.
    [
        1.0, 2.756, 5.404, 8.933, 13.34, 18.64, 24.81, 31.87, 39.81, 48.65, 58.36, 68.97, 80.46,
        92.84, 106.1, 120.3, 135.3, 151.2, 168.0, 185.7, 204.3, 223.7, 244.1, 265.3,
    ],
    // Circular membrane (zeros of the Bessel functions).
    [
        1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501, 3.6, 3.652, 4.06, 4.154, 4.231,
        4.601, 4.61, 4.832, 4.903, 5.131, 5.412, 5.54, 5.553, 5.65, 5.977, 6.019,
    ],
    // Square plate.
    [
        1.0, 2.5, 4.0, 5.0, 6.5, 8.5, 9.0, 10.0, 12.5, 13.0, 14.5, 16.0, 17.0, 18.5, 20.0, 20.5,
        22.5, 25.0, 26.0, 26.5, 29.0, 30.5, 32.0, 34.0,
    ],
];

#[derive(Clone, Copy, Default)]
struct Mode {
    /// Rotation per sample, scaled by the decay.
    cos: f32,
    sin: f32,
    gain: f32,
    loss: f32,
    real: f32,
    imaginary: f32,
}

pub(super) struct Modal {
    sample_rate: f32,
    modes: [Mode; MODES],
}

impl Modal {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            modes: [Mode::default(); MODES],
        }
    }

    pub(super) fn update(&mut self, patch: &Patch, frequency: f32, released: bool) {
        let position = patch.structure.clamp(0.0, 1.0) * (OBJECTS.len() - 1) as f32;
        let first = (position as usize).min(OBJECTS.len() - 2);
        let blend = position - first as f32;
        let brightness = patch.brightness.clamp(0.0, 1.0);
        let ring = ring_time(patch.damping, released);

        for (index, mode) in self.modes.iter_mut().enumerate() {
            let low = OBJECTS[first][index];
            let ratio = low * F32(OBJECTS[first + 1][index] / low).powf(F32(blend)).0;
            let hertz = frequency * ratio;
            if hertz >= 0.45 * self.sample_rate {
                *mode = Mode::default();
                continue;
            }
            // Higher modes die sooner, less so when bright.
            let time = ring / F32(ratio).powf(F32(1.2 - brightness)).0;
            let radius = F32(10.0).powf(F32(-3.0 / (time * self.sample_rate))).0;
            let omega = core::f32::consts::TAU * hertz / self.sample_rate;
            mode.cos = radius * F32(omega).cos().0;
            mode.sin = radius * F32(omega).sin().0;
            mode.loss = 1.0 - radius;
            // Where the object is struck weighs the modes unevenly.
            let strike = 0.15
                + F32(core::f32::consts::PI * 0.28 * (index + 1) as f32)
                    .sin()
                    .0
                    .abs();
            mode.gain = strike / F32(ratio).powf(F32(1.0 - brightness)).0;
        }
    }

    pub(super) fn next(&mut self, excitation: Excitation) -> f32 {
        // A saw's edge drives the modes far harder than noise does.
        let level = if excitation.periodic { 0.35 } else { 1.0 };
        let mut output = 0.0;
        for mode in &mut self.modes {
            let held_gain = if excitation.periodic {
                2.0 * mode.loss
            } else {
                F32(mode.loss).sqrt().0
            };
            let input = mode.gain * (excitation.burst + held_gain * excitation.held);
            let real = mode.cos * mode.real - mode.sin * mode.imaginary + input;
            mode.imaginary = mode.sin * mode.real + mode.cos * mode.imaginary;
            mode.real = real;
            output += mode.imaginary;
        }
        0.012 * level * output
    }
}
