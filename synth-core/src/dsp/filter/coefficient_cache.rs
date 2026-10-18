use crate::dsp::filter::FilterFrame;

/// Coefficients reused until the control revision or processing rate changes.
///
/// Frames carry a revision only while their controls are constant between
/// control ticks, so the expensive pitch-to-coefficient math runs once per tick.
#[derive(Clone, Copy, Default)]
pub(super) struct CoefficientCache<T> {
    key: [u32; 2],
    value: T,
}

impl<T: Copy> CoefficientCache<T> {
    pub(super) fn lookup(&self, frame: &FilterFrame, rate: f32) -> Option<T> {
        let revision = frame.coefficient_revision?;
        (self.key == [revision, rate.to_bits()]).then_some(self.value)
    }

    pub(super) fn store(&mut self, frame: &FilterFrame, rate: f32, value: T) -> T {
        if let Some(revision) = frame.coefficient_revision {
            self.key = [revision, rate.to_bits()];
            self.value = value;
        }
        value
    }

    pub(super) fn invalidate(&mut self) {
        self.key = [0; 2];
    }
}
