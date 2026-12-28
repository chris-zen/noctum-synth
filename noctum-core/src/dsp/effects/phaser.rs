//! Six-stage all-pass phaser swept by a sine LFO.

use noctum_placement::audio_rate;

use crate::math::PI;

use super::{CachedSqrt, advance_phase, sine, wrap01};

const RIGHT_PHASE_OFFSET: f32 = 0.33;

/// Settings of a [`StereoPhaser`] for one frame.
///
/// Each all-pass stage is the bilinear transform of an analogue first-order
/// all-pass, whose corner sweeps from `top_hz` toward `bottom_hz`; `depth`
/// sets how far it gets. Below a few kilohertz the response, and so the
/// notches, are the same at any sample rate.
#[derive(Clone, Copy, Debug, Default)]
pub struct StereoPhaserSettings {
    /// Sweep rate in hertz.
    pub rate_hz: f32,
    /// Sweep depth, 0 to 1.
    pub depth: f32,
    /// Analogue corner at the top of the sweep, in hertz.
    pub top_hz: f32,
    /// Analogue corner at the bottom of a full-depth sweep, in hertz.
    pub bottom_hz: f32,
    /// Gain of the chain's output fed back to its input, below 1. The input
    /// is scaled by `sqrt(1 - feedback)`, a compromise that keeps both chords
    /// and noise near their own level: the loop boosts low frequencies by up
    /// to `1 / sqrt(1 - feedback)` and cuts others.
    pub feedback: f32,
}

/// Stereo all-pass phaser. It returns the all-pass chain's output; mixing it
/// equally with the dry signal makes the notches.
#[derive(Default)]
pub struct StereoPhaser {
    phase: f32,
    left: AllpassChain,
    right: AllpassChain,
    coefficient_key: [u32; 3],
    top_coefficient: f32,
    coefficient_span: f32,
    input_gain: CachedSqrt,
}

impl StereoPhaser {
    /// Processes one frame. The right channel's sweep is a third of a cycle
    /// behind the left's.
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        settings: StereoPhaserSettings,
        sample_rate: f32,
    ) -> (f32, f32) {
        let key = [
            settings.top_hz.to_bits(),
            settings.bottom_hz.to_bits(),
            sample_rate.to_bits(),
        ];
        if self.coefficient_key != key {
            self.coefficient_key = key;
            self.top_coefficient = allpass_coefficient(settings.top_hz, sample_rate);
            self.coefficient_span =
                allpass_coefficient(settings.bottom_hz, sample_rate) - self.top_coefficient;
        }
        let phase_left = self.phase;
        let phase_right = wrap01(self.phase + RIGHT_PHASE_OFFSET);
        self.phase = advance_phase(self.phase, settings.rate_hz, sample_rate);
        let span = self.coefficient_span * settings.depth.clamp(0.0, 1.0);
        let coeff_left = self.top_coefficient + span * (0.5 + 0.5 * sine(phase_left));
        let coeff_right = self.top_coefficient + span * (0.5 + 0.5 * sine(phase_right));
        let feedback = settings.feedback.clamp(0.0, 0.95);
        let input_gain = self.input_gain.sqrt(1.0 - feedback);
        (
            self.left.process(left * input_gain, coeff_left, feedback),
            self.right
                .process(right * input_gain, coeff_right, feedback),
        )
    }

    /// Restarts the sweep and clears the all-pass state.
    pub fn clear(&mut self) {
        self.phase = 0.0;
        self.left = AllpassChain::default();
        self.right = AllpassChain::default();
    }
}

/// Coefficient `c` of the stage `(z⁻¹ - c) / (1 - c·z⁻¹)`: the bilinear
/// transform of the analogue all-pass `(ω - s) / (ω + s)` with `ω = 2π·corner_hz`.
/// It is `(1 - t) / (1 + t)` with `t = π·corner_hz / sample_rate`, and stays
/// inside (-1, 1) for any corner, even one above Nyquist.
fn allpass_coefficient(corner_hz: f32, sample_rate: f32) -> f32 {
    let t = PI * corner_hz.max(1.0) / sample_rate.max(1.0);
    (1.0 - t) / (1.0 + t)
}

#[derive(Default)]
struct AllpassChain {
    stages: [f32; 6],
    feedback_state: f32,
}

impl AllpassChain {
    fn process(&mut self, input: f32, coefficient: f32, feedback: f32) -> f32 {
        let mut value = input + self.feedback_state * feedback;
        for stage in &mut self.stages {
            let output = -coefficient * value + *stage;
            *stage = value + coefficient * output;
            value = output;
        }
        self.feedback_state = value;
        value
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::effects::phaser::allpass_coefficient;

    #[test]
    fn allpass_coefficient_matches_the_former_48_khz_coefficients() {
        // At 48 kHz these corners give the coefficients 0.12 and 0.84 that the
        // phaser used before it took hertz.
        assert!((allpass_coefficient(12_004.83, 48_000.0) - 0.12).abs() < 1e-5);
        assert!((allpass_coefficient(1_328.598, 48_000.0) - 0.84).abs() < 1e-5);
    }
}
