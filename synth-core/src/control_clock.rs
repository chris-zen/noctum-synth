//! Control-rate clock shared by every stage of the render path.
//!
//! Modulation runs once every `divisor` rendered samples. The clock marks the
//! samples on which a control update is due; audio-rate stages ignore it.

/// Largest accepted control-rate divisor.
pub const MAX_CONTROL_DIVISOR: u32 = 128;

/// Counts rendered samples and reports when a control tick is due.
///
/// With a divisor of 1 every sample is a tick, so the control rate equals the
/// sample rate. The first sample of every group of `divisor` samples is a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlClock {
    divisor: u32,
    phase: u32,
}

impl ControlClock {
    pub const fn every_sample() -> Self {
        Self {
            divisor: 1,
            phase: 0,
        }
    }

    pub const fn new(divisor: u32) -> Self {
        Self {
            divisor: clamp_divisor(divisor),
            phase: 0,
        }
    }

    pub const fn divisor(self) -> u32 {
        self.divisor
    }

    pub const fn is_tick(self) -> bool {
        self.phase == 0
    }

    pub const fn control_rate(self, sample_rate: f32) -> f32 {
        sample_rate / self.divisor as f32
    }

    pub const fn set_divisor(&mut self, divisor: u32) {
        self.divisor = clamp_divisor(divisor);
        self.phase = 0;
    }

    pub const fn reset(&mut self) {
        self.phase = 0;
    }

    pub const fn advance(&mut self) {
        self.phase += 1;
        if self.phase >= self.divisor {
            self.phase = 0;
        }
    }
}

impl Default for ControlClock {
    fn default() -> Self {
        Self::every_sample()
    }
}

const fn clamp_divisor(divisor: u32) -> u32 {
    if divisor < 1 {
        1
    } else if divisor > MAX_CONTROL_DIVISOR {
        MAX_CONTROL_DIVISOR
    } else {
        divisor
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    use crate::control_clock::{ControlClock, MAX_CONTROL_DIVISOR};

    fn tick_indices(clock: &mut ControlClock, samples: usize) -> Vec<usize> {
        let mut indices = Vec::new();
        for index in 0..samples {
            if clock.is_tick() {
                indices.push(index);
            }
            clock.advance();
        }
        indices
    }

    #[test]
    fn divisor_one_ticks_every_sample() {
        let mut clock = ControlClock::every_sample();
        assert_eq!(tick_indices(&mut clock, 4), [0, 1, 2, 3]);
    }

    #[test]
    fn divisor_n_ticks_on_the_first_sample_of_each_group() {
        let mut clock = ControlClock::new(4);
        assert_eq!(tick_indices(&mut clock, 12), [0, 4, 8]);
    }

    #[test]
    fn phase_persists_across_arbitrary_chunking() {
        let mut chunked = ControlClock::new(3);
        let mut chunked_ticks = Vec::new();
        let mut offset = 0;
        for chunk in [2usize, 5, 1, 7, 3] {
            for index in tick_indices(&mut chunked, chunk) {
                chunked_ticks.push(offset + index);
            }
            offset += chunk;
        }
        let mut continuous = ControlClock::new(3);
        assert_eq!(chunked_ticks, tick_indices(&mut continuous, 18));
        assert_eq!(chunked, continuous);
    }

    #[test]
    fn divisor_is_clamped() {
        assert_eq!(ControlClock::new(0).divisor(), 1);
        assert_eq!(
            ControlClock::new(MAX_CONTROL_DIVISOR + 10).divisor(),
            MAX_CONTROL_DIVISOR
        );
    }

    #[test]
    fn changing_the_divisor_restarts_the_phase_on_a_tick() {
        let mut clock = ControlClock::new(4);
        clock.advance();
        clock.advance();
        clock.set_divisor(2);
        assert!(clock.is_tick());
    }

    #[test]
    fn control_rate_is_sample_rate_over_divisor() {
        assert_eq!(ControlClock::new(4).control_rate(48_000.0), 12_000.0);
    }
}
