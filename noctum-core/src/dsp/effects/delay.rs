//! Feedback delays whose delay time crossfades or glides to new values.

use noctum_placement::audio_rate;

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

/// Settings of a [`DampedFeedbackDelay`] for one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct DampedFeedbackDelaySettings {
    /// Delay time in samples, clamped to the memory.
    pub delay_samples: f32,
    /// Gain of each repeat, before saturation.
    pub feedback: f32,
    /// Corner of the one-pole low-pass applied to each repeat, in hertz.
    pub damping_hz: f32,
}

/// Mono feedback delay whose repeats are low-passed and saturated: one channel
/// of a [`StereoFeedbackDelay`] with a drive of 1, for half its time and
/// memory. A new delay time is crossfaded to.
#[derive(Default)]
pub struct DampedFeedbackDelay {
    line: DelayLineState,
    time: DelayTimeCrossfade,
    damping: CachedOnePole,
    damped: f32,
}

impl DampedFeedbackDelay {
    /// Processes one sample and returns the damped repeats, or `None`, so the
    /// caller bypasses the effect, when `buffer` is too short.
    #[audio_rate]
    pub fn next(
        &mut self,
        input: f32,
        buffer: &mut [f32],
        settings: DampedFeedbackDelaySettings,
        sample_rate: f32,
    ) -> Option<f32> {
        let mut delay = DelayLine::new(buffer, &mut self.line)?;
        let (old, new, fade) =
            self.time
                .retarget(settings.delay_samples, delay.max_delay(), sample_rate);
        let delayed = delay.read_crossfaded(old, new, fade);
        let damping = self.damping.coefficient(settings.damping_hz, sample_rate);
        self.damped += (delayed - self.damped) * damping;
        delay.write(input + soft_clip(self.damped * settings.feedback, 1.0));
        Some(self.damped)
    }

    /// Processes the samples of `input`, with the result of [`Self::next`] for each to
    /// the last bit, in less time. Returns whether it did: not when `buffer` is too
    /// short, and then `output` is as it was. It must be as long as `input`.
    #[inline(never)]
    pub fn render(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        buffer: &mut [f32],
        settings: DampedFeedbackDelaySettings,
        sample_rate: f32,
    ) -> bool {
        let Some(mut delay) = DelayLine::new(buffer, &mut self.line) else {
            return false;
        };
        let damping = self.damping.coefficient(settings.damping_hz, sample_rate);
        let max_delay = delay.max_delay();
        let target = settings.delay_samples;
        let settled = self.time.settle(target, max_delay);
        let mut damped = self.damped;
        for (input, output) in input.iter().zip(output) {
            let delayed = match settled {
                Some(settled) => delay.read_crossfaded(settled, settled, 1.0),
                None => {
                    let (old, new, fade) = self.time.retarget(target, max_delay, sample_rate);
                    delay.read_crossfaded(old, new, fade)
                }
            };
            damped += (delayed - damped) * damping;
            delay.write(input + soft_clip(damped * settings.feedback, 1.0));
            *output = damped;
        }
        self.damped = damped;
        true
    }

    /// Forgets the line's history, the delay time and the damping state.
    pub fn clear(&mut self) {
        self.line.clear();
        self.time.clear();
        self.damped = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::effects::{DampedFeedbackDelay, DampedFeedbackDelaySettings};

    extern crate std;

    #[test]
    fn a_click_comes_back_after_the_delay_quieter_each_time() {
        let mut delay = DampedFeedbackDelay::default();
        let mut memory = std::vec![f32::NAN; 2_000];
        let settings = DampedFeedbackDelaySettings {
            delay_samples: 500.0,
            feedback: 0.5,
            damping_hz: 20_000.0,
        };
        let output: std::vec::Vec<f32> = (0..1_600)
            .map(|n| {
                let input = if n == 0 { 0.5 } else { 0.0 };
                delay
                    .next(input, &mut memory, settings, 48_000.0)
                    .unwrap_or(f32::NAN)
            })
            .collect();
        assert!(output[..500].iter().all(|x| *x == 0.0));
        let peak = |range: core::ops::Range<usize>| {
            output[range].iter().fold(0.0_f32, |a, x| a.max(x.abs()))
        };
        let first = peak(500..520);
        let second = peak(1_000..1_040);
        assert!(first > 0.3 && second > 0.05 && second < 0.6 * first);
    }

    #[test]
    fn a_run_is_the_samples_one_by_one_to_the_last_bit() {
        let mut memories = [std::vec![0.3; 2_000], std::vec![0.3; 2_000]];
        let [by_run, by_sample] = &mut memories;
        let (mut runs, mut samples) = <(DampedFeedbackDelay, DampedFeedbackDelay)>::default();
        for block in 0..600 {
            // Now and then a step too small to follow, and a long one.
            let settings = DampedFeedbackDelaySettings {
                delay_samples: [500.25, 505.0, 1_700.5, 3_000.0][block / 100 % 4],
                feedback: 0.9,
                damping_hz: if block < 300 { 3_000.0 } else { 900.0 },
            };
            let input: [f32; 32] =
                core::array::from_fn(|n| if block % 40 < 3 { n as f32 / 40.0 } else { 0.0 });
            let mut output = [0.0; 32];
            assert!(runs.render(&input, &mut output, by_run, settings, 48_000.0));
            for (input, output) in input.into_iter().zip(output) {
                let expected = samples.next(input, by_sample, settings, 48_000.0);
                assert_eq!(Some(output.to_bits()), expected.map(f32::to_bits));
            }
        }
    }
}
