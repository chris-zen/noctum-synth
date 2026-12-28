//! Feedback delay network: delay lines fed back through a Hadamard matrix.

use noctum_placement::audio_rate;

use crate::{
    dsp::effects::{CachedOnePole, delay_line::clamp_stored_sample},
    math::F32,
};

use super::{
    LayoutKey, ReverbSettings, decay_gain,
    delay_ring::{Line, QuadratureLfo, Ring, RingState, Sweep, place_lines, samples},
};

/// Shortest and longest feedback delay; the others are spaced geometrically.
const SHORTEST_SECONDS: f32 = 0.023;
const LONGEST_SECONDS: f32 = 0.067;
const DIFFUSER_SECONDS: [f32; 4] = [0.0048, 0.0036, 0.0127, 0.0093];
const DIFFUSER_GAIN: f32 = 0.6;
const MODULATION_HZ: f32 = 0.7;
/// Peak change of each feedback delay.
const MODULATION_SECONDS: f32 = 0.000_25;
const INPUT_GAIN: f32 = 0.25;
const OUTPUT_GAIN: f32 = 2.26;
const MAX_LINES: usize = 16;
/// Most frames that [`FdnReverb::render`] takes through one part of the network
/// before the next.
const MAX_RUN: usize = 32;

/// Stereo reverb: the input, summed to mono, is diffused by four all-passes
/// and fed to `LINES` damped delay lines that feed back into one another
/// through a Hadamard matrix. Echoes multiply on every pass, so the tail is
/// far denser than a comb reverb's, and slow delay modulation breaks up its
/// ringing.
///
/// `LINES` is 4, 8 or 16: more lines are denser and cost more.
#[derive(Debug)]
pub struct FdnReverb<const LINES: usize = 8> {
    layout: Layout<LINES>,
    ring: RingState,
    lfo: QuadratureLfo,
    damping: CachedOnePole,
    tone: [f32; LINES],
    gains: [f32; LINES],
    gains_for: Option<u32>,
}

impl<const LINES: usize> Default for FdnReverb<LINES> {
    fn default() -> Self {
        const {
            assert!(LINES.is_power_of_two() && LINES >= 4 && LINES <= MAX_LINES);
        }
        Self {
            layout: Layout::default(),
            ring: RingState::default(),
            lfo: QuadratureLfo::default(),
            damping: CachedOnePole::default(),
            tone: [0.0; LINES],
            gains: [0.0; LINES],
            gains_for: None,
        }
    }
}

impl<const LINES: usize> FdnReverb<LINES> {
    /// Processes one frame. Returns `None`, so the caller bypasses the
    /// effect, when `buffer` is too short for the delay lines.
    #[inline]
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: ReverbSettings,
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        let key = LayoutKey::new(buffer.len(), sample_rate);
        if self.layout.key != Some(key) {
            self.layout = Layout::prepare(key, sample_rate)?;
            self.clear();
        }
        let decay_bits = settings.decay_seconds.to_bits();
        if self.gains_for != Some(decay_bits) {
            self.gains_for = Some(decay_bits);
            for (gain, delay) in self.gains.iter_mut().zip(self.layout.delays) {
                *gain = decay_gain(delay, settings.decay_seconds, sample_rate);
            }
        }
        let layout = &self.layout;
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        let (sine, cosine) = self.lfo.next(layout.lfo_step);
        let sweeps = [sine, cosine, -sine, -cosine];
        let mut ring = Ring::new(&mut buffer[..layout.size], self.ring);

        let mut input = clamp_stored_sample((left + right) * 0.5) * INPUT_GAIN;
        for (line, delay) in layout.diffusers.into_iter().zip(layout.diffuser_delays) {
            input = ring.allpass(line, delay, input, DIFFUSER_GAIN);
        }

        let mut lines = [0.0; LINES];
        let mut wet_left = 0.0;
        let mut wet_right = 0.0;
        for index in 0..LINES {
            let delay = layout.delays[index] + sweeps[index % 4] * layout.depth;
            let delayed = ring.read_fractional(layout.lines[index], delay);
            self.tone[index] += (delayed - self.tone[index]) * tone;
            let value = self.tone[index] * self.gains[index];
            lines[index] = value;
            // Two orthogonal rows of the matrix, so the sides decorrelate.
            wet_left += if index % 2 == 0 { value } else { -value };
            wet_right += if index % 4 < 2 { value } else { -value };
        }
        hadamard(&mut lines);
        for (index, (line, feedback)) in layout.lines.into_iter().zip(lines).enumerate() {
            let injected = if index % 3 == 0 { -input } else { input };
            ring.write(line, injected + feedback * layout.matrix_scale);
        }
        self.ring.advance(layout.size);
        let gain = OUTPUT_GAIN * layout.output_scale;
        Some((wet_left * gain, wet_right * gain))
    }

    /// Processes a frame for each sample of `input`, which goes to both sides. The
    /// result is that of [`Self::next`] for each, to the last bit, in much less time.
    /// Returns whether it did: not when `buffer` is too short for the delay lines, and
    /// then the outputs are as they were. They must be as long as `input`.
    #[inline(never)]
    pub fn render(
        &mut self,
        input: &[f32],
        [left, right]: [&mut [f32]; 2],
        buffer: &mut [f32],
        settings: ReverbSettings,
        sample_rate: f32,
    ) -> bool {
        if self.prepare(buffer.len(), settings, sample_rate).is_none() {
            return false;
        }
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        // What the lines return in a run must be from before it.
        let shortest = self.layout.delays[0] - 2.0 * self.layout.depth;
        let run = (shortest as usize).clamp(1, MAX_RUN);
        let buffer = &mut buffer[..self.layout.size];
        let sides = left.chunks_mut(run).zip(right.chunks_mut(run));
        for (input, (left, right)) in input.chunks(run).zip(sides) {
            self.render_run(input, left, right, buffer, tone);
        }
        true
    }

    /// Takes a run through one part of the network after the other. All lines are read
    /// before anything is written, since a run of one is written into what was the end
    /// of the one before.
    #[inline(always)]
    fn render_run(
        &mut self,
        input: &[f32],
        left: &mut [f32],
        right: &mut [f32],
        buffer: &mut [f32],
        tone: f32,
    ) {
        let samples = input.len();
        let layout = &self.layout;
        let mut sweeps = [[0.0; MAX_RUN]; 2];
        let [sines, cosines] = &mut sweeps;
        for (sine, cosine) in sines.iter_mut().zip(cosines).take(samples) {
            let (now, a_quarter_on) = self.lfo.next(layout.lfo_step);
            *sine = now * layout.depth;
            *cosine = a_quarter_on * layout.depth;
        }

        let mut ring = Ring::new(buffer, self.ring);
        let mut lines = [[0.0; MAX_RUN]; LINES];
        for (index, values) in lines.iter_mut().enumerate() {
            let sweep = Sweep {
                delay: layout.delays[index],
                offsets: &sweeps[index % 2][..samples],
                sign: if index % 4 < 2 { 1.0 } else { -1.0 },
            };
            ring.read_run(layout.lines[index], sweep, &mut values[..samples]);
        }

        let mut diffused = [0.0; MAX_RUN];
        let diffused = &mut diffused[..samples];
        for (diffused, input) in diffused.iter_mut().zip(input) {
            *diffused = clamp_stored_sample(*input) * INPUT_GAIN;
        }
        for (line, delay) in layout.diffusers.into_iter().zip(layout.diffuser_delays) {
            ring.allpass_run(line, delay, diffused, DIFFUSER_GAIN);
        }

        let gain = OUTPUT_GAIN * layout.output_scale;
        let mut toned = self.tone;
        for (n, (left, right)) in left.iter_mut().zip(right).enumerate() {
            let mut frame = [0.0; LINES];
            // Two orthogonal rows of the matrix, so the sides decorrelate.
            let (mut wet_left, mut wet_right) = (0.0, 0.0);
            for index in 0..LINES {
                toned[index] += (lines[index][n] - toned[index]) * tone;
                let value = toned[index] * self.gains[index];
                frame[index] = value;
                wet_left += if index % 2 == 0 { value } else { -value };
                wet_right += if index % 4 < 2 { value } else { -value };
            }
            (*left, *right) = (wet_left * gain, wet_right * gain);
            hadamard(&mut frame);
            for (index, feedback) in frame.into_iter().enumerate() {
                let input = diffused[n];
                let injected = if index % 3 == 0 { -input } else { input };
                lines[index][n] = injected + feedback * layout.matrix_scale;
            }
        }
        self.tone = toned;
        for (line, values) in layout.lines.iter().zip(&lines) {
            ring.write_run(*line, &values[..samples]);
        }
        self.ring.advance_by(samples, layout.size);
    }

    /// Brings the layout and the gains up to date. `None` without enough memory.
    /// [`Self::next`] has the same lines of its own: with a call to this, the compiler
    /// makes other machine code of it, and firmware that is in use would change.
    #[inline(always)]
    fn prepare(
        &mut self,
        buffer_len: usize,
        settings: ReverbSettings,
        sample_rate: f32,
    ) -> Option<()> {
        let key = LayoutKey::new(buffer_len, sample_rate);
        if self.layout.key != Some(key) {
            self.layout = Layout::prepare(key, sample_rate)?;
            self.clear();
        }
        let decay_bits = settings.decay_seconds.to_bits();
        if self.gains_for != Some(decay_bits) {
            self.gains_for = Some(decay_bits);
            for (gain, delay) in self.gains.iter_mut().zip(self.layout.delays) {
                *gain = decay_gain(delay, settings.decay_seconds, sample_rate);
            }
        }
        Some(())
    }

    /// Forgets the tail.
    pub fn clear(&mut self) {
        self.ring.clear();
        self.lfo = QuadratureLfo::default();
        self.tone = [0.0; LINES];
        self.gains_for = None;
    }
}

#[derive(Clone, Copy, Debug)]
struct Layout<const LINES: usize> {
    key: Option<LayoutKey>,
    size: usize,
    lines: [Line; LINES],
    delays: [f32; LINES],
    diffusers: [Line; 4],
    diffuser_delays: [usize; 4],
    depth: f32,
    lfo_step: f32,
    /// Makes the Hadamard matrix orthogonal: `1 / sqrt(LINES)`.
    matrix_scale: f32,
    output_scale: f32,
}

impl<const LINES: usize> Default for Layout<LINES> {
    fn default() -> Self {
        Self {
            key: None,
            size: 0,
            lines: [Line::default(); LINES],
            delays: [1.0; LINES],
            diffusers: [Line::default(); 4],
            diffuser_delays: [1; 4],
            depth: 0.0,
            lfo_step: 0.0,
            matrix_scale: 0.0,
            output_scale: 0.0,
        }
    }
}

impl<const LINES: usize> Layout<LINES> {
    fn prepare(key: LayoutKey, sample_rate: f32) -> Option<Self> {
        let spread = F32(LONGEST_SECONDS / SHORTEST_SECONDS).ln().as_f32();
        let times: [f32; LINES] = core::array::from_fn(|index| {
            let position = index as f32 / (LINES - 1) as f32;
            SHORTEST_SECONDS * F32(spread * position).exp().as_f32()
        });
        // The ring takes the network's lines and then the diffusers.
        let mut seconds = [0.0; MAX_LINES + 4];
        for (slot, time) in seconds.iter_mut().zip(times) {
            *slot = time + 2.0 * MODULATION_SECONDS;
        }
        seconds[MAX_LINES..].copy_from_slice(&DIFFUSER_SECONDS);
        let placement = place_lines(seconds, sample_rate, key.buffer_len)?;
        let rate = placement.rate;
        let mut layout = Self {
            key: Some(key),
            size: placement.size,
            depth: MODULATION_SECONDS * rate,
            lfo_step: QuadratureLfo::step(MODULATION_HZ, sample_rate),
            matrix_scale: 1.0 / F32(LINES as f32).sqrt().as_f32(),
            output_scale: 1.0 / F32(LINES as f32).sqrt().as_f32(),
            ..Self::default()
        };
        for (index, time) in times.into_iter().enumerate() {
            layout.lines[index] = placement.lines[index];
            layout.delays[index] = samples(time, rate).max(2) as f32;
        }
        for (index, time) in DIFFUSER_SECONDS.into_iter().enumerate() {
            let line = placement.lines[MAX_LINES + index];
            layout.diffusers[index] = line;
            layout.diffuser_delays[index] = samples(time, rate).min(line.len);
        }
        Some(layout)
    }
}

/// The fast Walsh-Hadamard transform, unscaled.
#[inline(always)]
fn hadamard<const N: usize>(values: &mut [f32; N]) {
    let mut half = 1;
    while half < N {
        let mut start = 0;
        while start < N {
            for index in start..start + half {
                let (a, b) = (values[index], values[index + half]);
                values[index] = a + b;
                values[index + half] = a - b;
            }
            start += 2 * half;
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern crate std;

    const RATE: f32 = 48_000.0;

    #[test]
    fn a_run_is_the_frames_one_by_one_to_the_last_bit() {
        // Room for the lines as they are, and so little that they return within a run.
        for memory in [19_200, 700, 90] {
            for run in [1, 7, 32, 50] {
                assert_same::<4>(memory, run);
                assert_same::<8>(memory, run);
                assert_same::<16>(memory, run);
            }
        }
    }

    #[test]
    fn a_run_without_enough_memory_leaves_the_outputs() {
        let mut sides = [[7.0; 4]; 2];
        let [left, right] = &mut sides;
        let settings = ReverbSettings::default();
        let mut reverb = FdnReverb::<8>::default();
        assert!(!reverb.render(&[1.0; 4], [left, right], &mut [0.0; 8], settings, RATE));
        assert_eq!(sides, [[7.0; 4]; 2]);
    }

    /// Plays noise and then its tail, in runs of `run` and frame by frame, with other
    /// settings halfway.
    fn assert_same<const LINES: usize>(memory: usize, run: usize) {
        let mut noise = 1_u32;
        let input: std::vec::Vec<f32> = (0..12_000)
            .map(|n| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if n % 6_000 < 3_000 {
                    noise as f32 / u32::MAX as f32 - 0.5
                } else {
                    0.0
                }
            })
            .collect();
        let settings = |n: usize| ReverbSettings {
            decay_seconds: if n < 7_000 { 1.5 } else { 0.4 },
            damping_hz: if n < 7_000 { 4_000.0 } else { 9_000.0 },
        };
        let mut memories = [std::vec![0.3; memory], std::vec![0.3; memory]];
        let [by_run, by_frame] = &mut memories;
        let mut runs = FdnReverb::<LINES>::default();
        let mut frames = FdnReverb::<LINES>::default();
        for (index, input) in input.chunks(run).enumerate() {
            let settings = settings(index * run);
            let mut sides = [[0.0; 50]; 2];
            let [left, right] = &mut sides;
            let outputs = [&mut left[..input.len()], &mut right[..input.len()]];
            let rendered = runs.render(input, outputs, by_run, settings, RATE);
            for (n, sample) in input.iter().enumerate() {
                let frame = frames.next(*sample, *sample, by_frame, settings, RATE);
                assert_eq!(rendered, frame.is_some());
                let expected = frame.unwrap_or_default();
                let bits = |(left, right): (f32, f32)| (left.to_bits(), right.to_bits());
                assert_eq!(
                    bits((left[n], right[n])),
                    bits(expected),
                    "{LINES} lines, {memory} samples, frame {n} of run {index} of {run}"
                );
            }
        }
    }
}
