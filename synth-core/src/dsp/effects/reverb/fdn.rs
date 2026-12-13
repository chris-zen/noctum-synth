//! Feedback delay network: delay lines fed back through a Hadamard matrix.

use synth_placement::audio_rate;

use crate::{
    dsp::effects::{CachedOnePole, delay_line::clamp_stored_sample},
    math::F32,
};

use super::{
    LayoutKey, ReverbSettings, decay_gain,
    delay_ring::{Line, QuadratureLfo, Ring, RingState, place_lines, samples},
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
