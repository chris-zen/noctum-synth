//! Feedback delays whose delay time crossfades or glides to new values.

use synth_placement::audio_rate;

use crate::dsp::effects::{
    DelayLine, DelayLineState, DelayTimeCrossfade, DelayTimeGlide, split_stereo,
};

use super::{CachedOnePole, soft_clip};

/// Mono feedback delay: the input is the mean of left and right, and the
/// repeats are returned on both channels.
#[derive(Default)]
pub struct MonoFeedbackDelay {
    line: DelayLineState,
    time: DelayTimeCrossfade,
}

impl MonoFeedbackDelay {
    /// Processes one frame. `delay_samples` is clamped to the memory, and
    /// `feedback` is the gain of each repeat. Returns `None`, so the caller
    /// bypasses the effect, when `buffer` is too short.
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        delay_samples: f32,
        feedback: f32,
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        let mut delay = DelayLine::new(buffer, &mut self.line)?;
        let (old, new, fade) = self
            .time
            .retarget(delay_samples, delay.max_delay(), sample_rate);
        let delayed = delay.read_crossfaded(old, new, fade);
        delay.write((left + right) * 0.5 + delayed * feedback);
        Some((delayed, delayed))
    }

    /// Forgets the line's history and its delay time.
    pub fn clear(&mut self) {
        self.line.clear();
        self.time.clear();
    }
}

/// Settings of a [`StereoFeedbackDelay`] for one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct StereoFeedbackDelaySettings {
    /// Delay time in samples, clamped to the memory.
    pub delay_samples: f32,
    /// Gain of each repeat, before saturation.
    pub feedback: f32,
    /// Gain into the `tanh` that saturates each repeat.
    pub saturation_drive: f32,
    /// Corner of a one-pole low-pass applied to each repeat, in hertz, or
    /// `None` for no damping. With damping, the output is the damped signal.
    pub damping_hz: Option<f32>,
    /// How a new delay time is reached. `None` crossfades to it, as a digital
    /// delay does, so the repeats never change pitch. `Some(corner_hz)`
    /// glides the read head there, bending the repeats' pitch like a tape or
    /// bucket-brigade delay, and lets modulation up to about `corner_hz`
    /// sweep the time.
    pub time_glide_hz: Option<f32>,
}

/// Independent left and right feedback delays with saturating repeats and
/// optional damping.
#[derive(Default)]
pub struct StereoFeedbackDelay {
    left_line: DelayLineState,
    right_line: DelayLineState,
    time: DelayTimeCrossfade,
    glide: DelayTimeGlide,
    damping: CachedOnePole,
    damped_left: f32,
    damped_right: f32,
}

impl StereoFeedbackDelay {
    /// Processes one frame, using each half of `buffer` for one channel.
    /// Returns `None`, so the caller bypasses the effect, when `buffer` is
    /// too short.
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: StereoFeedbackDelaySettings,
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        let (left_buffer, right_buffer) = split_stereo(buffer)?;
        let mut left_delay = DelayLine::new(left_buffer, &mut self.left_line)?;
        let mut right_delay = DelayLine::new(right_buffer, &mut self.right_line)?;
        let max_delay = left_delay.max_delay().min(right_delay.max_delay());
        let (mut delayed_left, mut delayed_right) = match settings.time_glide_hz {
            Some(corner_hz) => {
                let delay =
                    self.glide
                        .retarget(settings.delay_samples, max_delay, corner_hz, sample_rate);
                (left_delay.read(delay), right_delay.read(delay))
            }
            None => {
                let (old, new, fade) =
                    self.time
                        .retarget(settings.delay_samples, max_delay, sample_rate);
                (
                    left_delay.read_crossfaded(old, new, fade),
                    right_delay.read_crossfaded(old, new, fade),
                )
            }
        };
        if let Some(damping_hz) = settings.damping_hz {
            let damping = self.damping.coefficient(damping_hz, sample_rate);
            self.damped_left += (delayed_left - self.damped_left) * damping;
            self.damped_right += (delayed_right - self.damped_right) * damping;
            delayed_left = self.damped_left;
            delayed_right = self.damped_right;
        }
        left_delay
            .write(left + soft_clip(delayed_left * settings.feedback, settings.saturation_drive));
        right_delay
            .write(right + soft_clip(delayed_right * settings.feedback, settings.saturation_drive));
        Some((delayed_left, delayed_right))
    }

    /// Forgets the lines' history, the delay time and the damping state.
    pub fn clear(&mut self) {
        self.left_line.clear();
        self.right_line.clear();
        self.time.clear();
        self.glide.clear();
        self.damped_left = 0.0;
        self.damped_right = 0.0;
    }
}
