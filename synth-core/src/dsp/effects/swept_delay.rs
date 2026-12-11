//! A short delay swept by a sine LFO: the core of chorus and flanger effects.

use crate::dsp::effects::{DelayLine, DelayLineState, split_stereo};

use super::{advance_phase, sine, wrap01};

/// Settings of a [`SweptDelay`] for one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct SweptDelaySettings {
    /// Sweep rate in hertz.
    pub rate_hz: f32,
    /// Delay at the middle of the sweep, in milliseconds.
    pub centre_ms: f32,
    /// How far the sweep moves either side of the centre, in milliseconds.
    pub depth_ms: f32,
    /// Phase of the right channel's sweep relative to the left, in cycles.
    pub right_phase_offset: f32,
    /// Gain of the delayed signal fed back into the line, below 1, or `None`
    /// for no feedback path. The input is scaled by `sqrt(1 - feedback²)`,
    /// so the comb keeps the signal's power on average: its peaks are louder
    /// than the input and its troughs quieter.
    pub feedback: Option<f32>,
}

/// Stereo swept delay. It returns only the delayed signal; the caller mixes
/// in the dry signal.
#[derive(Default)]
pub struct SweptDelay {
    left_line: DelayLineState,
    right_line: DelayLineState,
    phase: f32,
    /// The last feedback and the input gain worked out for it.
    input_gain: Option<(f32, f32)>,
}

impl SweptDelay {
    /// Processes one frame, using each half of `buffer` for one channel.
    /// Returns `None`, so the caller bypasses the effect, when `buffer` is
    /// too short.
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: SweptDelaySettings,
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        let (left_buffer, right_buffer) = split_stereo(buffer)?;
        let mut left_delay = DelayLine::new(left_buffer, &mut self.left_line)?;
        let mut right_delay = DelayLine::new(right_buffer, &mut self.right_line)?;
        let phase_left = self.phase;
        let phase_right = wrap01(self.phase + settings.right_phase_offset);
        self.phase = advance_phase(self.phase, settings.rate_hz, sample_rate);
        let delay_left =
            (settings.centre_ms + sine(phase_left) * settings.depth_ms) * 0.001 * sample_rate;
        let delay_right =
            (settings.centre_ms + sine(phase_right) * settings.depth_ms) * 0.001 * sample_rate;
        let wet_left = left_delay.read(delay_left);
        let wet_right = right_delay.read(delay_right);
        match settings.feedback {
            Some(feedback) => {
                let feedback = feedback.clamp(0.0, 0.95);
                let input_gain = match self.input_gain {
                    Some((cached, gain)) if cached == feedback => gain,
                    _ => {
                        let gain = libm::sqrtf(1.0 - feedback * feedback);
                        self.input_gain = Some((feedback, gain));
                        gain
                    }
                };
                left_delay.write(left * input_gain + wet_left * feedback);
                right_delay.write(right * input_gain + wet_right * feedback);
            }
            None => {
                left_delay.write(left);
                right_delay.write(right);
            }
        }
        Some((wet_left, wet_right))
    }

    /// Forgets the lines' history and restarts the sweep.
    pub fn clear(&mut self) {
        self.left_line.clear();
        self.right_line.clear();
        self.phase = 0.0;
    }
}
