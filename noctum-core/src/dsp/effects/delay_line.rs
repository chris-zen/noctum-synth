//! Delay memory borrowed per call, and two ways to follow delay-time
//! changes: a crossfade between read heads, or a glide of one read head.

use noctum_placement::audio_rate;

use super::{CachedOnePole, smoothstep};

/// Shortest delay a read may request, in samples.
pub const MIN_DELAY_SAMPLES: f32 = 1.0;
/// Shortest delay memory a block accepts; shorter memory bypasses the block.
pub const MIN_BUFFER_SAMPLES: usize = 4;

const DELAY_TIME_CROSSFADE_SECONDS: f32 = 0.035;
const DELAY_TIME_CHANGE_THRESHOLD_SAMPLES: f32 = 8.0;
/// Fastest a gliding read head moves, in samples of delay per sample: the
/// pitch of the repeats stays between half and one and a half times the
/// original.
const MAX_GLIDE_SAMPLES_PER_SAMPLE: f32 = 0.5;

/// Write cursor plus the amount of history that belongs to the current
/// activation. Shared delay memory is deliberately not cleared on the audio
/// thread; samples older than `written` are treated exactly like zero-filled
/// memory until the line has been primed again.
#[derive(Clone, Copy, Debug, Default)]
pub struct DelayLineState {
    pub(super) index: usize,
    pub(super) written: usize,
}

impl DelayLineState {
    /// Forgets the line's history without touching its memory.
    #[inline]
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// A delay line: borrowed memory plus its [`DelayLineState`].
pub struct DelayLine<'a> {
    samples: &'a mut [f32],
    state: &'a mut DelayLineState,
}

impl<'a> DelayLine<'a> {
    /// Returns `None` when `samples` is shorter than [`MIN_BUFFER_SAMPLES`].
    pub fn new(samples: &'a mut [f32], state: &'a mut DelayLineState) -> Option<Self> {
        if samples.len() < MIN_BUFFER_SAMPLES {
            return None;
        }
        if state.index >= samples.len() {
            state.clear();
        }
        state.written = state.written.min(samples.len());
        Some(Self { samples, state })
    }

    /// Longest delay a read can reach, in samples.
    pub fn max_delay(&self) -> f32 {
        (self.samples.len() - 2) as f32
    }

    /// Reads `delay_samples` behind the write cursor, with linear interpolation.
    #[audio_rate]
    pub fn read(&self, delay_samples: f32) -> f32 {
        let len = self.samples.len();
        let delay = delay_samples.clamp(MIN_DELAY_SAMPLES, self.max_delay());
        // The position lies in `index + 2 ..= index + len - 1`: positive, so
        // truncation is the floor, and below `2 * len`, so one subtraction
        // wraps it. Both are exact for any memory under 2^23 samples.
        let read_position = self.state.index as f32 + len as f32 - delay;
        let read_floor = read_position as usize;
        let fraction = read_position - read_floor as f32;
        let base = if read_floor >= len {
            read_floor - len
        } else {
            read_floor
        };
        let next = if base + 1 == len { 0 } else { base + 1 };
        self.valid_sample(base) * (1.0 - fraction) + self.valid_sample(next) * fraction
    }

    /// Reads `delay_samples`, at least 2, behind the write cursor, with Hermite
    /// interpolation: for a loop that a wave runs through many times, where
    /// linear interpolation would dull it.
    #[audio_rate]
    pub fn read_hermite(&self, delay_samples: f32) -> f32 {
        let len = self.samples.len();
        let delay = delay_samples.clamp(2.0, self.max_delay());
        let whole = delay as usize;
        let t = delay - whole as f32;
        let at = |age: usize| {
            let position = self.state.index + len - age;
            self.valid_sample(if position >= len {
                position - len
            } else {
                position
            })
        };
        let (y0, y1, y2, y3) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }

    /// Reads between two delays, `fade` of the way from `old` to `new`:
    /// [`crossfade`](super::crossfade) of the two reads. When both delays are
    /// equal, as they are outside a delay-time change, it reads once.
    #[inline]
    pub fn read_crossfaded(&self, old: f32, new: f32, fade: f32) -> f32 {
        if old.to_bits() == new.to_bits() {
            // `crossfade(x, x, fade)` is `x + 0.0`, which turns -0 into +0.
            self.read(new) + 0.0
        } else {
            super::crossfade(self.read(old), self.read(new), fade)
        }
    }

    /// Writes one sample, bounded to ±2 (NaN is stored as −2), and advances.
    pub fn write(&mut self, sample: f32) {
        self.samples[self.state.index] = clamp_stored_sample(sample);
        self.state.index += 1;
        if self.state.index == self.samples.len() {
            self.state.index = 0;
        }
        self.state.written = (self.state.written + 1).min(self.samples.len());
    }

    #[inline]
    fn valid_sample(&self, index: usize) -> f32 {
        if self.state.written == self.samples.len() {
            return self.samples[index];
        }
        let age = if self.state.index >= index {
            self.state.index - index
        } else {
            self.state.index + self.samples.len() - index
        };
        if age != 0 && age <= self.state.written {
            self.samples[index]
        } else {
            0.0
        }
    }
}

/// Splits delay memory into equal left and right halves, or returns `None`
/// when either half would be shorter than [`MIN_BUFFER_SAMPLES`].
pub fn split_stereo(buffer: &mut [f32]) -> Option<(&mut [f32], &mut [f32])> {
    let midpoint = buffer.len() / 2;
    let (left, right) = buffer.split_at_mut(midpoint);
    (left.len() >= MIN_BUFFER_SAMPLES && right.len() >= MIN_BUFFER_SAMPLES).then_some((left, right))
}

/// Bounds a sample written to delay memory. Unlike `f32::clamp`, `max` and
/// `min` discard NaN, so delay memory can never hold one.
#[inline(always)]
#[allow(clippy::manual_clamp, reason = "clamp keeps NaN; max/min discard it")]
pub(super) fn clamp_stored_sample(sample: f32) -> f32 {
    sample.max(-2.0).min(2.0)
}

/// Moves a delay's read position to a new time by crossfading between the
/// old and new read heads over 35 ms, instead of jumping or sweeping.
///
/// Changes under eight samples are ignored, and a change that arrives during
/// a crossfade waits for it to finish.
#[derive(Debug, Default)]
pub struct DelayTimeCrossfade {
    active: f32,
    next: f32,
    pending: f32,
    crossfade: f32,
    initialized: bool,
}

impl DelayTimeCrossfade {
    /// Sets the wanted delay for this sample and returns the old delay, the
    /// new delay and the weight of the new one.
    #[audio_rate]
    pub fn retarget(&mut self, target: f32, max_delay: f32, sample_rate: f32) -> (f32, f32, f32) {
        let target = target.clamp(MIN_DELAY_SAMPLES, max_delay.max(MIN_DELAY_SAMPLES));
        if !self.initialized {
            self.initialized = true;
            self.active = target;
            self.next = target;
            self.pending = target;
            self.crossfade = 1.0;
            return (target, target, 1.0);
        }
        self.pending = target;
        if self.crossfade >= 1.0 {
            self.active = self.next.clamp(MIN_DELAY_SAMPLES, max_delay);
            if (self.pending - self.active).abs() > DELAY_TIME_CHANGE_THRESHOLD_SAMPLES {
                self.next = self.pending;
                self.crossfade = 0.0;
            }
        }
        self.active = self.active.clamp(MIN_DELAY_SAMPLES, max_delay);
        self.next = self.next.clamp(MIN_DELAY_SAMPLES, max_delay);
        let fade = smoothstep(self.crossfade);
        if self.crossfade < 1.0 {
            let step = (1.0 / (sample_rate * DELAY_TIME_CROSSFADE_SECONDS)).clamp(0.0001, 1.0);
            self.crossfade = (self.crossfade + step).min(1.0);
        }
        (self.active, self.next, fade)
    }

    /// The delay that [`Self::retarget`] would return as both the old and the new one
    /// from here on, or `None` if a change is under way or `target` starts one.
    pub(super) fn settle(&mut self, target: f32, max_delay: f32) -> Option<f32> {
        let target = target.clamp(MIN_DELAY_SAMPLES, max_delay.max(MIN_DELAY_SAMPLES));
        let delay = self.next.clamp(MIN_DELAY_SAMPLES, max_delay);
        let is_settled = self.initialized
            && self.crossfade >= 1.0
            && (target - delay).abs() <= DELAY_TIME_CHANGE_THRESHOLD_SAMPLES;
        if !is_settled {
            return None;
        }
        self.pending = target;
        self.active = delay;
        self.next = delay;
        Some(delay)
    }

    /// Forgets the current delay, so the next target is taken at once.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Moves a delay's single read head smoothly toward each new time, as a
/// tape or bucket-brigade delay does when its speed or clock changes: the
/// repeats bend in pitch while the time moves.
///
/// The time follows a one-pole low-pass, so modulation passes through up to
/// about its corner, and moves at most half a sample per sample.
#[derive(Debug, Default)]
pub struct DelayTimeGlide {
    current: f32,
    smoothing: CachedOnePole,
    initialized: bool,
}

impl DelayTimeGlide {
    /// Moves toward `target` for this sample and returns the delay to read.
    /// `corner_hz` is the corner of the smoothing.
    #[audio_rate]
    pub fn retarget(
        &mut self,
        target: f32,
        max_delay: f32,
        corner_hz: f32,
        sample_rate: f32,
    ) -> f32 {
        let target = target.clamp(MIN_DELAY_SAMPLES, max_delay.max(MIN_DELAY_SAMPLES));
        if !self.initialized {
            self.initialized = true;
            self.current = target;
            return target;
        }
        let coefficient = self.smoothing.coefficient(corner_hz, sample_rate);
        let step = ((target - self.current) * coefficient)
            .clamp(-MAX_GLIDE_SAMPLES_PER_SAMPLE, MAX_GLIDE_SAMPLES_PER_SAMPLE);
        self.current = (self.current + step).clamp(MIN_DELAY_SAMPLES, max_delay);
        self.current
    }

    /// Forgets the current delay, so the next target is taken at once.
    pub fn clear(&mut self) {
        self.current = 0.0;
        self.initialized = false;
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        dsp::effects::split_stereo,
        math::{F32, TAU},
    };

    use super::{DelayLine, DelayLineState, DelayTimeGlide, MAX_GLIDE_SAMPLES_PER_SAMPLE};

    extern crate std;

    #[test]
    fn glide_follows_slow_modulation_without_steps() {
        let sample_rate = 48_000.0;
        let mut glide = DelayTimeGlide::default();
        let mut previous = glide.retarget(2_400.0, 48_000.0, 10.0, sample_rate);
        let mut largest_step: f32 = 0.0;
        // A 0.5 Hz sweep of ±2 samples, updated every 8 samples as the
        // control clock does: the crossfade would ignore it entirely.
        for n in 1..96_000 {
            let held = (n / 8 * 8) as f32;
            let target = 2_400.0 + 2.0 * F32(TAU * 0.5 * held / sample_rate).sin().as_f32();
            let delay = glide.retarget(target, 48_000.0, 10.0, sample_rate);
            largest_step = largest_step.max((delay - previous).abs());
            previous = delay;
        }
        let mut lowest = f32::MAX;
        let mut highest = f32::MIN;
        for n in 96_000..192_000 {
            let target = 2_400.0 + 2.0 * F32(TAU * 0.5 * n as f32 / sample_rate).sin().as_f32();
            let delay = glide.retarget(target, 48_000.0, 10.0, sample_rate);
            lowest = lowest.min(delay);
            highest = highest.max(delay);
        }
        assert!(highest - lowest > 3.5, "sweep {lowest}..{highest}");
        assert!(largest_step < 0.01, "largest step {largest_step}");
    }

    #[test]
    fn glide_limits_the_pitch_bend_of_a_large_jump() {
        let mut glide = DelayTimeGlide::default();
        let mut previous = glide.retarget(48_000.0, 48_000.0, 10.0, 48_000.0);
        for _ in 0..48_000 {
            let delay = glide.retarget(480.0, 48_000.0, 10.0, 48_000.0);
            assert!((previous - delay).abs() <= MAX_GLIDE_SAMPLES_PER_SAMPLE);
            previous = delay;
        }
    }

    #[test]
    fn hermite_reads_a_sine_closely_and_old_memory_as_silence() {
        let mut memory = [1.0; 64];
        let mut state = DelayLineState::default();
        let mut line = DelayLine::new(&mut memory, &mut state).unwrap();
        assert_eq!(line.read_hermite(7.5), 0.0);
        let sine = |n: f32| F32(TAU * n / 16.0).sin().as_f32();
        for n in 0..100 {
            line.write(sine(n as f32));
        }
        for delay in [2.0, 2.25, 17.5, 61.75, 62.0] {
            let expected = sine(100.0 - delay);
            let read = line.read_hermite(delay);
            assert!((read - expected).abs() < 0.01, "{delay}: {read}");
        }
    }

    #[test]
    fn daisy_sized_pool_provides_one_second_per_stereo_channel() {
        let mut buffer = std::vec![0.0; 96_000];
        let (left, right) = split_stereo(&mut buffer).unwrap();
        assert_eq!(left.len(), 48_000);
        assert_eq!(right.len(), 48_000);
    }
}
