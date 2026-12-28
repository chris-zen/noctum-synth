//! Ring modulation by a sine carrier.

use noctum_placement::audio_rate;

use super::{advance_phase, sine};

/// Multiplies both channels by a free-running sine carrier.
#[derive(Default)]
pub struct RingModulator {
    phase: f32,
}

impl RingModulator {
    /// Processes one frame with the carrier at `frequency_hz`.
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        frequency_hz: f32,
        sample_rate: f32,
    ) -> (f32, f32) {
        self.phase = advance_phase(self.phase, frequency_hz, sample_rate);
        let carrier = sine(self.phase);
        (left * carrier, right * carrier)
    }

    /// Restarts the carrier.
    pub fn clear(&mut self) {
        self.phase = 0.0;
    }
}
