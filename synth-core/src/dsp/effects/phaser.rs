//! Six-stage all-pass phaser swept by a sine LFO.

use super::{advance_phase, sine, wrap01};

const RIGHT_PHASE_OFFSET: f32 = 0.33;

/// Settings of a [`StereoPhaser`] for one frame.
///
/// The all-pass coefficient sweeps from `min_coefficient` up to
/// `min_coefficient + coefficient_range * depth`.
#[derive(Clone, Copy, Debug)]
pub struct StereoPhaserSettings {
    /// Sweep rate in hertz.
    pub rate_hz: f32,
    /// Sweep depth, 0 to 1.
    pub depth: f32,
    /// All-pass coefficient at the bottom of the sweep.
    pub min_coefficient: f32,
    /// Coefficient span of a full-depth sweep.
    pub coefficient_range: f32,
    /// Gain of the chain's output fed back to its input.
    pub feedback: f32,
}

/// Stereo all-pass phaser. It returns the all-pass chain's output; mixing it
/// with the dry signal makes the notches.
#[derive(Default)]
pub struct StereoPhaser {
    phase: f32,
    left: AllpassChain,
    right: AllpassChain,
}

impl StereoPhaser {
    /// Processes one frame. The right channel's sweep is a third of a cycle
    /// behind the left's.
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        settings: StereoPhaserSettings,
        sample_rate: f32,
    ) -> (f32, f32) {
        let phase_left = self.phase;
        let phase_right = wrap01(self.phase + RIGHT_PHASE_OFFSET);
        self.phase = advance_phase(self.phase, settings.rate_hz, sample_rate);
        let coeff_left = settings.min_coefficient
            + settings.coefficient_range * (0.5 + 0.5 * sine(phase_left)) * settings.depth;
        let coeff_right = settings.min_coefficient
            + settings.coefficient_range * (0.5 + 0.5 * sine(phase_right)) * settings.depth;
        (
            self.left.process(left, coeff_left, settings.feedback),
            self.right.process(right, coeff_right, settings.feedback),
        )
    }

    /// Restarts the sweep and clears the all-pass state.
    pub fn clear(&mut self) {
        self.phase = 0.0;
        self.left = AllpassChain::default();
        self.right = AllpassChain::default();
    }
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
