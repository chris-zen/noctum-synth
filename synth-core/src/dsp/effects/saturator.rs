//! `tanh` saturation followed by a one-pole tone filter.

use super::soft_clip;

/// Stereo `tanh` saturator with a one-pole low-pass after it.
#[derive(Default)]
pub struct Saturator {
    tone_left: f32,
    tone_right: f32,
}

impl Saturator {
    /// Processes one frame. `drive` is the gain into `tanh`, and `tone` is the
    /// low-pass coefficient (0 to 1; higher is brighter).
    pub fn next(&mut self, left: f32, right: f32, drive: f32, tone: f32) -> (f32, f32) {
        self.tone_left += (soft_clip(left, drive) - self.tone_left) * tone;
        self.tone_right += (soft_clip(right, drive) - self.tone_right) * tone;
        (self.tone_left, self.tone_right)
    }

    /// Clears the tone filter.
    pub fn clear(&mut self) {
        self.tone_left = 0.0;
        self.tone_right = 0.0;
    }
}
