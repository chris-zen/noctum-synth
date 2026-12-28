//! A value that moves to its target in a straight line.

use noctum_placement::audio_rate;

/// Steps a coefficient per sample between control updates, so that it reaches
/// each new target exactly when the next one may arrive.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinearRamp {
    value: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl LinearRamp {
    pub const fn new(value: f32) -> Self {
        Self {
            value,
            target: value,
            step: 0.0,
            remaining: 0,
        }
    }

    /// Moves to `target` over the next `samples` calls of [`Self::next`]; 0
    /// jumps there.
    pub fn set_target(&mut self, target: f32, samples: u32) {
        if samples == 0 {
            *self = Self::new(target);
            return;
        }
        self.target = target;
        self.step = (target - self.value) / samples as f32;
        self.remaining = samples;
    }

    pub const fn value(&self) -> f32 {
        self.value
    }

    pub const fn is_moving(&self) -> bool {
        self.remaining > 0
    }

    #[inline]
    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.value = if self.remaining == 0 {
                self.target
            } else {
                self.value + self.step
            };
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reaches_the_target_on_the_last_step_and_stays() {
        let mut ramp = LinearRamp::new(1.0);
        ramp.set_target(2.0, 4);
        let values: [f32; 5] = core::array::from_fn(|_| ramp.next());
        assert_eq!(values, [1.25, 1.5, 1.75, 2.0, 2.0]);
        assert!(!ramp.is_moving());
    }

    #[test]
    fn a_new_target_starts_from_the_current_value() {
        let mut ramp = LinearRamp::new(0.0);
        ramp.set_target(1.0, 2);
        ramp.next();
        ramp.set_target(0.0, 2);
        assert_eq!([ramp.next(), ramp.next()], [0.25, 0.0]);
        ramp.set_target(3.0, 0);
        assert_eq!(ramp.next(), 3.0);
    }
}
