//! Delay lines of different lengths packed into one ring of borrowed memory.
//!
//! Every line is a region of the ring, and one cursor moving backwards one
//! sample per frame ages all of them at once. A line is written at its start
//! and read any number of samples later, so a reverb tank can tap it anywhere.

use crate::{dsp::effects::delay_line::clamp_stored_sample, math::F32};

/// One delay line's region of a [`Ring`].
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Line {
    start: usize,
    /// Longest delay the line can be read at, in samples.
    pub(super) len: usize,
}

/// Places `lines` one after another in at most `capacity` samples. Their
/// lengths are given in seconds. If they do not fit, all are shortened by the
/// same factor, and the returned rate (samples per second of nominal delay)
/// is lower than `sample_rate`.
pub(super) fn place_lines<const N: usize>(
    seconds: [f32; N],
    sample_rate: f32,
    capacity: usize,
) -> Option<Placement<N>> {
    // Each line needs one cell beyond its length, and at least two samples of
    // delay, plus one for rounding.
    if capacity < 4 * N {
        return None;
    }
    let nominal: f32 = seconds.iter().map(|time| time * sample_rate).sum();
    let fit = ((capacity - 4 * N) as f32 / nominal.max(1.0)).min(1.0);
    let rate = sample_rate * fit;
    let mut lines = [Line::default(); N];
    let mut size = 0;
    for (line, time) in lines.iter_mut().zip(seconds) {
        line.start = size;
        line.len = samples(time, rate).max(2);
        size += line.len + 1;
    }
    (size <= capacity).then_some(Placement { lines, size, rate })
}

/// A delay of `seconds` in whole samples at `rate`, at least one.
pub(super) fn samples(seconds: f32, rate: f32) -> usize {
    ((seconds * rate + 0.5) as usize).max(1)
}

/// The lines [`place_lines`] laid out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placement<const N: usize> {
    pub(super) lines: [Line; N],
    /// Samples of memory the lines occupy.
    pub(super) size: usize,
    pub(super) rate: f32,
}

/// Where a ring's cursor is, and how much of it has been written since it was
/// last cleared. Older samples read as silence, so shared memory never has to
/// be cleared on the audio thread.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RingState {
    head: usize,
    written: usize,
}

impl RingState {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Ends the frame: every line's contents are now one sample older.
    #[inline(always)]
    pub(super) fn advance(&mut self, size: usize) {
        self.head = if self.head == 0 {
            size - 1
        } else {
            self.head - 1
        };
        if self.written < size {
            self.written += 1;
        }
    }

    /// Frames since the ring was cleared, counted up to its size.
    pub(super) fn written(&self) -> usize {
        self.written
    }
}

/// A ring's memory for one frame.
pub(super) struct Ring<'a> {
    samples: &'a mut [f32],
    state: RingState,
}

impl<'a> Ring<'a> {
    /// `samples` must be exactly the placement's size.
    #[inline(always)]
    pub(super) fn new(samples: &'a mut [f32], state: RingState) -> Self {
        debug_assert!(state.head < samples.len());
        Self { samples, state }
    }

    /// The sample written to `line` `delay` frames ago, `1..=line.len`.
    #[inline(always)]
    pub(super) fn read(&self, line: Line, delay: usize) -> f32 {
        debug_assert!(delay >= 1 && delay <= line.len);
        if delay <= self.state.written {
            self.samples[self.index(line.start + delay)]
        } else {
            0.0
        }
    }

    /// [`Self::read`] between two whole delays, by linear interpolation.
    /// `delay` is limited to the line.
    #[inline(always)]
    pub(super) fn read_fractional(&self, line: Line, delay: f32) -> f32 {
        let delay = delay.max(1.0).min((line.len - 1) as f32);
        let whole = delay as usize;
        let fraction = delay - whole as f32;
        let newer = self.read(line, whole);
        newer + (self.read(line, whole + 1) - newer) * fraction
    }

    /// Writes this frame's input of `line`, bounded as delay memory is.
    #[inline(always)]
    pub(super) fn write(&mut self, line: Line, sample: f32) {
        let index = self.index(line.start);
        self.samples[index] = clamp_stored_sample(sample);
    }

    /// A Schroeder all-pass over `line`, `H = (z^-D - g) / (1 - g z^-D)`.
    #[inline(always)]
    pub(super) fn allpass(&mut self, line: Line, delay: usize, input: f32, gain: f32) -> f32 {
        let delayed = self.read(line, delay);
        self.finish_allpass(line, delayed, input, gain)
    }

    /// [`Self::allpass`] with a fractional, possibly moving, delay.
    #[inline(always)]
    pub(super) fn allpass_fractional(
        &mut self,
        line: Line,
        delay: f32,
        input: f32,
        gain: f32,
    ) -> f32 {
        let delayed = self.read_fractional(line, delay);
        self.finish_allpass(line, delayed, input, gain)
    }

    #[inline(always)]
    fn finish_allpass(&mut self, line: Line, delayed: f32, input: f32, gain: f32) -> f32 {
        let stored = input + delayed * gain;
        self.write(line, stored);
        delayed - stored * gain
    }

    #[inline(always)]
    fn index(&self, offset: usize) -> usize {
        let index = self.state.head + offset;
        if index >= self.samples.len() {
            index - self.samples.len()
        } else {
            index
        }
    }
}

/// A sine and cosine pair for delay modulation, advanced by two multiplies.
#[derive(Clone, Copy, Debug)]
pub(super) struct QuadratureLfo {
    sine: f32,
    cosine: f32,
}

impl Default for QuadratureLfo {
    fn default() -> Self {
        Self {
            sine: 0.0,
            cosine: 1.0,
        }
    }
}

impl QuadratureLfo {
    /// The step of a `frequency_hz` oscillation, for [`Self::next`].
    pub(super) fn step(frequency_hz: f32, sample_rate: f32) -> f32 {
        2.0 * F32(core::f32::consts::PI * frequency_hz / sample_rate)
            .sin()
            .as_f32()
    }

    /// Advances and returns the sine and cosine, both within about ±1.
    #[inline(always)]
    pub(super) fn next(&mut self, step: f32) -> (f32, f32) {
        self.sine += step * self.cosine;
        self.cosine -= step * self.sine;
        (self.sine, self.cosine)
    }
}

#[cfg(test)]
mod tests {
    use super::{Ring, RingState, place_lines};

    extern crate std;

    #[test]
    fn every_line_returns_what_was_written_that_many_frames_ago() {
        let placement = place_lines([5.0, 11.0, 2.0], 1.0, 100).unwrap();
        let mut memory = std::vec![f32::NAN; placement.size];
        let mut state = RingState::default();
        for frame in 0..200 {
            let mut ring = Ring::new(&mut memory, state);
            for (number, line) in placement.lines.into_iter().enumerate() {
                for delay in 1..=line.len {
                    let expected = if delay <= frame {
                        value(number, frame - delay)
                    } else {
                        0.0
                    };
                    assert_eq!(ring.read(line, delay), expected, "frame {frame}");
                }
                ring.write(line, value(number, frame));
            }
            state.advance(placement.size);
        }
    }

    #[test]
    fn lines_that_do_not_fit_are_shortened_together() {
        let placement = place_lines([1.0, 2.0], 1_000.0, 308).unwrap();
        assert!(placement.size <= 308);
        let [short, long] = placement.lines;
        assert_eq!((short.len, long.len), (100, 200));
        assert!(place_lines([1.0, 2.0], 1_000.0, 7).is_none());
    }

    fn value(line: usize, frame: usize) -> f32 {
        ((line * 31 + frame * 7) % 97) as f32 / 97.0
    }
}
