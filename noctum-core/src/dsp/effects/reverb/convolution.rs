//! Convolution reverb by uniformly partitioned overlap-save.

use noctum_placement::audio_rate;

use crate::{
    dsp::effects::{CachedOnePole, delay_line::clamp_stored_sample},
    math::F32,
};

use super::{
    LayoutKey, ReverbSettings, decay_gain,
    fft::{fill_twiddles, transform},
};

/// Samples in each partition of the impulse response.
const BLOCK: usize = 128;
/// Points of each transform.
const POINTS: usize = 2 * BLOCK;
/// Floats of a complex transform.
const SPECTRUM: usize = 2 * POINTS;
/// Floats kept of a real signal's spectrum: bins 0 to `BLOCK`.
const REAL_SPECTRUM: usize = 2 * (BLOCK + 1);
/// Floats of memory each partition takes: its response and one input block.
const PARTITION: usize = SPECTRUM + REAL_SPECTRUM;
/// Twiddles, scratch, accumulator, three input blocks and two stereo outputs.
const FIXED: usize = POINTS + 2 * SPECTRUM + 3 * BLOCK + 4 * BLOCK;

/// A stereo impulse response, read a frame at a time while it is loaded.
pub trait ImpulseResponse {
    /// Frames in the response, at the rate the reverb runs at.
    fn len(&self) -> usize;

    /// The left and right values of frame `index`, below [`Self::len`].
    fn frame(&self, index: usize) -> (f32, f32);

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ImpulseResponse for [(f32, f32)] {
    fn len(&self) -> usize {
        <[(f32, f32)]>::len(self)
    }

    fn frame(&self, index: usize) -> (f32, f32) {
        self[index]
    }
}

/// A built-in response: steady stereo noise with a short fade in. The
/// reverb's decay setting turns it into a smooth, featureless room, so no
/// recorded response has to be stored.
#[derive(Clone, Copy, Debug)]
pub struct NoiseImpulse {
    len: usize,
    fade_in: usize,
    amplitude: f32,
}

impl NoiseImpulse {
    /// `seconds` of noise at `sample_rate`.
    pub fn new(seconds: f32, sample_rate: f32) -> Self {
        Self {
            len: (seconds * sample_rate) as usize,
            fade_in: ((0.004 * sample_rate) as usize).max(1),
            // Keeps the energy of the first second the same at any rate.
            amplitude: 3.06 / F32(sample_rate.max(1.0)).sqrt().as_f32(),
        }
    }
}

impl ImpulseResponse for NoiseImpulse {
    fn len(&self) -> usize {
        self.len
    }

    fn frame(&self, index: usize) -> (f32, f32) {
        let gain = self.amplitude * (index as f32 / self.fade_in as f32).min(1.0);
        let number = index as u32;
        (noise(number * 2) * gain, noise(number * 2 + 1) * gain)
    }
}

/// Stereo convolution reverb: the input, summed to mono, convolved with a
/// stereo impulse response in partitions of 128 frames.
///
/// The output lags the input by 256 frames, which serves as pre-delay. The
/// response is multiplied by an envelope falling 60 dB over the decay
/// setting, and the damping setting is a low-pass on the output.
///
/// The memory holds 770 floats per partition plus 2,176, so it bounds the
/// response length: about one frame of response per six floats. A longer
/// response is cut off there. The response loads one partition per 128 frames,
/// so after a reset the tail grows to its full length over that time. Call
/// [`Self::clear`] when changing the response.
///
/// The cost grows with the response length and suits desktop hosts. On a
/// 480 MHz Cortex-M7 with the memory in SDRAM, a 0.3 s response at 24 kHz
/// takes about 40 % of the processor, and one at 48 kHz does not run in real
/// time.
#[derive(Debug, Default)]
pub struct ConvolutionReverb {
    key: Option<(LayoutKey, usize)>,
    /// Partitions the response occupies.
    partitions: usize,
    /// Partitions of the response transformed so far.
    loaded: usize,
    /// Input spectra held since the reset, up to `partitions`.
    history: usize,
    /// Where the newest input spectrum is.
    newest: usize,
    /// Partitions being convolved in this block, and how many are done.
    active: usize,
    done: usize,
    position: usize,
    block: usize,
    /// Envelope of the next partition, and its fall per partition.
    envelope: f32,
    envelope_step: f32,
    decay_for: Option<u32>,
    damping: CachedOnePole,
    tone: (f32, f32),
}

impl ConvolutionReverb {
    /// Processes one frame. Returns `None`, so the caller bypasses the
    /// effect, when `buffer` is too short for one partition or `response` is
    /// empty.
    #[audio_rate]
    pub fn next<R: ImpulseResponse + ?Sized>(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: ReverbSettings,
        sample_rate: f32,
        response: &R,
    ) -> Option<(f32, f32)> {
        let key = (LayoutKey::new(buffer.len(), sample_rate), response.len());
        if self.key != Some(key) {
            let capacity = buffer.len().checked_sub(FIXED)? / PARTITION;
            let partitions = capacity.min(response.len().div_ceil(BLOCK));
            if partitions == 0 {
                return None;
            }
            self.clear();
            self.key = Some(key);
            self.partitions = partitions;
        }
        let decay_bits = settings.decay_seconds.to_bits();
        if self.decay_for != Some(decay_bits) {
            self.decay_for = Some(decay_bits);
            self.envelope_step = decay_gain(BLOCK as f32, settings.decay_seconds, sample_rate);
        }
        let (fixed, partitions) = buffer.split_at_mut(FIXED);
        let (twiddles, fixed) = fixed.split_at_mut(POINTS);
        let (scratch, fixed) = fixed.split_at_mut(SPECTRUM);
        let (accumulator, fixed) = fixed.split_at_mut(SPECTRUM);
        let (inputs, outputs) = fixed.split_at_mut(3 * BLOCK);
        if self.block == 0 && self.position == 0 {
            fill_twiddles(twiddles);
            inputs.fill(0.0);
            outputs.fill(0.0);
        }
        let (responses, spectra) = partitions.split_at_mut(self.partitions * SPECTRUM);
        let spectra = &mut spectra[..self.partitions * REAL_SPECTRUM];

        let position = self.position;
        let playing = (self.block % 2) * 2 * BLOCK;
        let wet = (
            outputs[playing + 2 * position],
            outputs[playing + 2 * position + 1],
        );
        let collecting = self.block % 3;
        inputs[collecting * BLOCK + position] = clamp_stored_sample((left + right) * 0.5);

        if position == 0 {
            // Transform the last two complete blocks.
            let older = (self.block + 1) % 3;
            let newer = (self.block + 2) % 3;
            scratch.fill(0.0);
            for index in 0..BLOCK {
                scratch[2 * index] = inputs[older * BLOCK + index];
                scratch[2 * (BLOCK + index)] = inputs[newer * BLOCK + index];
            }
            transform(scratch, twiddles, false);
            self.newest = (self.newest + 1) % self.partitions;
            let start = self.newest * REAL_SPECTRUM;
            spectra[start..start + REAL_SPECTRUM].copy_from_slice(&scratch[..REAL_SPECTRUM]);
            self.history = (self.history + 1).min(self.partitions);
            accumulator.fill(0.0);
            self.active = self.history.min(self.loaded);
            self.done = 0;
            self.envelope = 1.0;
        }
        // Spread the partitions evenly over the block.
        let due = (self.active * (position + 1)).div_ceil(BLOCK);
        while self.done < due.min(self.active) {
            let age = self.done;
            let slot = (self.newest + self.partitions - age) % self.partitions;
            multiply_accumulate(
                accumulator,
                &spectra[slot * REAL_SPECTRUM..][..REAL_SPECTRUM],
                &responses[age * SPECTRUM..][..SPECTRUM],
                self.envelope,
            );
            self.envelope *= self.envelope_step;
            self.done += 1;
        }
        if position == BLOCK / 2 && self.loaded < self.partitions {
            let first = self.loaded * BLOCK;
            scratch.fill(0.0);
            for index in 0..BLOCK.min(response.len() - first) {
                let (left, right) = response.frame(first + index);
                scratch[2 * index] = left;
                scratch[2 * index + 1] = right;
            }
            transform(scratch, twiddles, false);
            responses[self.loaded * SPECTRUM..][..SPECTRUM].copy_from_slice(scratch);
            self.loaded += 1;
        }
        self.position += 1;
        if self.position == BLOCK {
            transform(accumulator, twiddles, true);
            let next = ((self.block + 1) % 2) * 2 * BLOCK;
            // Overlap-save: only the second half is a linear convolution. The
            // real part is the left side, the imaginary part the right.
            for index in 0..2 * BLOCK {
                outputs[next + index] = accumulator[POINTS + index] / POINTS as f32;
            }
            self.position = 0;
            // Six blocks is a whole turn of both the input and output slots.
            self.block += 1;
            if self.block == 7 {
                self.block = 1;
            }
        }
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        self.tone.0 += (wet.0 - self.tone.0) * tone;
        self.tone.1 += (wet.1 - self.tone.1) * tone;
        Some(self.tone)
    }

    /// Forgets the tail and the loaded response.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Adds `gain` times the product of a real signal's spectrum and a complex
/// response's spectrum to `accumulator`.
#[inline(always)]
fn multiply_accumulate(accumulator: &mut [f32], input: &[f32], response: &[f32], gain: f32) {
    let (low, high) = accumulator.split_at_mut(REAL_SPECTRUM);
    let (response_low, response_high) = response.split_at(REAL_SPECTRUM);
    let (input, _) = input.as_chunks::<2>();
    for ((out, x), h) in low
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(input)
        .zip(response_low.as_chunks::<2>().0)
    {
        let (re, im) = (x[0] * gain, x[1] * gain);
        out[0] += re * h[0] - im * h[1];
        out[1] += re * h[1] + im * h[0];
    }
    // A real signal's upper bins mirror its lower ones, conjugated.
    for ((out, x), h) in high
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(input[1..BLOCK].iter().rev())
        .zip(response_high.as_chunks::<2>().0)
    {
        let (re, im) = (x[0] * gain, -x[1] * gain);
        out[0] += re * h[0] - im * h[1];
        out[1] += re * h[1] + im * h[0];
    }
}

/// A repeatable value in -1..1 for each number.
fn noise(number: u32) -> f32 {
    let mut value = number.wrapping_add(0x9e37_79b9);
    value = (value ^ (value >> 16)).wrapping_mul(0x85eb_ca6b);
    value = (value ^ (value >> 13)).wrapping_mul(0xc2b2_ae35);
    value ^= value >> 16;
    (value >> 8) as f32 / (1 << 23) as f32 - 1.0
}

#[cfg(test)]
mod tests {
    use crate::dsp::effects::{ConvolutionReverb, ReverbSettings};

    use super::{BLOCK, FIXED, PARTITION};

    extern crate std;

    #[test]
    fn convolves_with_the_response_two_blocks_late() {
        let response: std::vec::Vec<(f32, f32)> = (0..3 * BLOCK)
            .map(|n| {
                (
                    ((n * 7 % 31) as f32 - 15.0) / 60.0,
                    ((n * 11 % 29) as f32 - 14.0) / 60.0,
                )
            })
            .collect();
        let mut reverb = ConvolutionReverb::default();
        // Memory full of another effect's samples.
        let mut memory = std::vec![1.5; FIXED + 3 * PARTITION];
        let settings = ReverbSettings {
            decay_seconds: 1.0e9,
            damping_hz: 1.0e9,
        };
        // Past the loading of the response and several turns of the slots.
        let impulses = [2_000, 2_077, 3_501];
        let tone = crate::dsp::effects::one_pole_coefficient(1.0e9, 48_000.0);
        let mut smoothed = (0.0, 0.0);
        for n in 0..6_000 {
            let input = if impulses.contains(&n) { 1.0 } else { 0.0 };
            let output = reverb
                .next(input, input, &mut memory, settings, 48_000.0, &response[..])
                .unwrap();
            let mut expected = (0.0, 0.0);
            for start in impulses {
                let age = n as isize - start as isize - 2 * BLOCK as isize;
                if age >= 0 && (age as usize) < response.len() {
                    expected.0 += response[age as usize].0;
                    expected.1 += response[age as usize].1;
                }
            }
            smoothed.0 += (expected.0 - smoothed.0) * tone;
            smoothed.1 += (expected.1 - smoothed.1) * tone;
            assert!(
                (output.0 - smoothed.0).abs() < 2.0e-3 && (output.1 - smoothed.1).abs() < 2.0e-3,
                "frame {n}: {output:?} vs {smoothed:?}"
            );
        }
    }
}
