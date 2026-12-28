//! One-pole stereo high-pass filter.

use noctum_placement::audio_rate;

use crate::math::TAU;

/// One-pole stereo high-pass filter with an output gain.
///
/// The coefficient is recomputed only when the cutoff or the sample rate
/// changes.
#[derive(Default)]
pub struct StereoHighPass {
    left: OnePoleHighPass,
    right: OnePoleHighPass,
    coefficient_key: [u32; 2],
    coefficient: f32,
}

impl StereoHighPass {
    /// Processes one frame. `cutoff_hz` is clamped to 20 Hz .. 0.45 × the
    /// sample rate.
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        cutoff_hz: f32,
        output_gain: f32,
        sample_rate: f32,
    ) -> (f32, f32) {
        let key = [cutoff_hz.to_bits(), sample_rate.to_bits()];
        if self.coefficient_key != key {
            let rc = 1.0 / (TAU * cutoff_hz.clamp(20.0, sample_rate * 0.45));
            let dt = 1.0 / sample_rate.max(1.0);
            self.coefficient = rc / (rc + dt);
            self.coefficient_key = key;
        }
        (
            self.left.process(left, self.coefficient) * output_gain,
            self.right.process(right, self.coefficient) * output_gain,
        )
    }

    /// Clears the filter state.
    pub fn clear(&mut self) {
        self.left = OnePoleHighPass::default();
        self.right = OnePoleHighPass::default();
    }
}

#[derive(Default)]
struct OnePoleHighPass {
    previous_input: f32,
    previous_output: f32,
}

impl OnePoleHighPass {
    fn process(&mut self, input: f32, coefficient: f32) -> f32 {
        let output = coefficient * (self.previous_output + input - self.previous_input);
        self.previous_input = input;
        self.previous_output = output;
        output
    }
}
