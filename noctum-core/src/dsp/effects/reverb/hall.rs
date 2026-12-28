//! A modulated hall: a ring of all-pass and delay sections.

use noctum_placement::audio_rate;

use crate::dsp::effects::{CachedOnePole, delay_line::clamp_stored_sample};

use super::{
    LayoutKey, ReverbSettings, decay_gain,
    delay_ring::{Line, QuadratureLfo, Ring, RingState, place_lines, samples},
};

const PRE_DELAY_SECONDS: f32 = 0.02;
const DIFFUSER_SECONDS: [f32; 4] = [0.0043, 0.0031, 0.0117, 0.0089];
const DIFFUSER_GAIN: f32 = 0.65;
/// Each section: modulated all-pass, delay, all-pass, delay.
const SECTION_SECONDS: [[f32; 4]; 4] = [
    [0.0227, 0.0631, 0.0383, 0.0479],
    [0.0305, 0.0713, 0.0449, 0.0537],
    [0.0253, 0.0791, 0.0331, 0.0593],
    [0.0359, 0.0677, 0.0497, 0.0419],
];
const MODULATED_GAIN: f32 = 0.6;
const FIXED_GAIN: f32 = -0.5;
const MODULATION_HZ: f32 = 0.5;
/// Peak change of each modulated all-pass's delay.
const MODULATION_SECONDS: f32 = 0.0006;
const INPUT_GAIN: f32 = 0.2;
const OUTPUT_GAIN: f32 = 1.19;
/// Pre-delay, four input diffusers and four sections of four.
const LINES: usize = 21;
const FIRST_SECTION_LINE: usize = 5;
/// Output taps: section, which of its two delays (1 or 3), position as a
/// fraction of that delay, and sign. Left, then right.
const TAPS: [[(usize, usize, f32, f32); 4]; 2] = [
    [
        (0, 1, 0.19, 1.0),
        (1, 3, 0.61, -1.0),
        (2, 1, 0.73, 1.0),
        (3, 3, 0.29, -1.0),
    ],
    [
        (1, 1, 0.23, 1.0),
        (0, 3, 0.67, -1.0),
        (3, 1, 0.79, 1.0),
        (2, 3, 0.37, -1.0),
    ],
];

/// Stereo hall reverb: the input, summed to mono, passes a pre-delay and four
/// all-passes and enters every section of a ring of four. Each section is a
/// modulated all-pass, a delay, damping, a second all-pass and a second delay.
/// It builds up more slowly than [`PlateReverb`](super::PlateReverb), over
/// longer delays, and its modulation gives the tail a chorus-like movement.
#[derive(Debug, Default)]
pub struct HallReverb {
    layout: Layout,
    ring: RingState,
    lfo: QuadratureLfo,
    damping: CachedOnePole,
    tone: [f32; 4],
    gain: f32,
    gain_for: Option<u32>,
}

impl HallReverb {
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
        if self.gain_for != Some(decay_bits) {
            self.gain_for = Some(decay_bits);
            // The gain is applied twice in each of the four sections.
            self.gain = decay_gain(
                self.layout.loop_samples * 0.125,
                settings.decay_seconds,
                sample_rate,
            );
        }
        let layout = &self.layout;
        let gain = self.gain;
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        let (sine, cosine) = self.lfo.next(layout.lfo_step);
        let sweeps = [sine, cosine, -sine, -cosine];
        let mut ring = Ring::new(&mut buffer[..layout.size], self.ring);

        let mut input = clamp_stored_sample((left + right) * 0.5) * INPUT_GAIN;
        let pre_delay = layout.lines[0];
        let delayed = ring.read(pre_delay, pre_delay.len);
        ring.write(pre_delay, input);
        input = delayed;
        for index in 0..4 {
            input = ring.allpass(
                layout.lines[1 + index],
                layout.diffuser_delays[index],
                input,
                DIFFUSER_GAIN,
            );
        }

        let last = layout.section_line(3, 3);
        let mut carried = ring.read(last, layout.delays[3][3]) * gain;
        for section in 0..4 {
            let mut value = ring.allpass_fractional(
                layout.section_line(section, 0),
                layout.delays[section][0] as f32 + sweeps[section] * layout.depth,
                carried + input,
                MODULATED_GAIN,
            );
            let first = layout.section_line(section, 1);
            let delayed = ring.read(first, layout.delays[section][1]);
            ring.write(first, value);
            self.tone[section] += (delayed - self.tone[section]) * tone;
            value = ring.allpass(
                layout.section_line(section, 2),
                layout.delays[section][2],
                self.tone[section] * gain,
                FIXED_GAIN,
            );
            let second = layout.section_line(section, 3);
            // The last section's second delay was read before the loop.
            if section < 3 {
                carried = ring.read(second, layout.delays[section][3]) * gain;
            }
            ring.write(second, value);
        }

        let outputs: [f32; 2] = core::array::from_fn(|side| {
            let mut sum = 0.0;
            for (index, (section, stage, _, sign)) in TAPS[side].into_iter().enumerate() {
                sum += sign
                    * ring.read(
                        layout.section_line(section, stage),
                        layout.taps[side][index],
                    );
            }
            sum * OUTPUT_GAIN
        });
        self.ring.advance(layout.size);
        Some((outputs[0], outputs[1]))
    }

    /// Forgets the tail.
    pub fn clear(&mut self) {
        self.ring.clear();
        self.lfo = QuadratureLfo::default();
        self.tone = [0.0; 4];
        self.gain_for = None;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Layout {
    key: Option<LayoutKey>,
    size: usize,
    lines: [Line; LINES],
    diffuser_delays: [usize; 4],
    delays: [[usize; 4]; 4],
    taps: [[usize; 4]; 2],
    depth: f32,
    lfo_step: f32,
    /// Samples of delay once round the ring.
    loop_samples: f32,
}

impl Layout {
    fn prepare(key: LayoutKey, sample_rate: f32) -> Option<Self> {
        let mut seconds = [0.0; LINES];
        seconds[0] = PRE_DELAY_SECONDS;
        seconds[1..FIRST_SECTION_LINE].copy_from_slice(&DIFFUSER_SECONDS);
        for (section, times) in SECTION_SECONDS.into_iter().enumerate() {
            for (stage, time) in times.into_iter().enumerate() {
                let room = if stage == 0 {
                    2.0 * MODULATION_SECONDS
                } else {
                    0.0
                };
                seconds[FIRST_SECTION_LINE + 4 * section + stage] = time + room;
            }
        }
        let placement = place_lines(seconds, sample_rate, key.buffer_len)?;
        let rate = placement.rate;
        let mut layout = Self {
            key: Some(key),
            size: placement.size,
            lines: placement.lines,
            depth: MODULATION_SECONDS * rate,
            lfo_step: QuadratureLfo::step(MODULATION_HZ, sample_rate),
            ..Self::default()
        };
        for (index, time) in DIFFUSER_SECONDS.into_iter().enumerate() {
            layout.diffuser_delays[index] = samples(time, rate).min(layout.lines[1 + index].len);
        }
        for (section, times) in SECTION_SECONDS.into_iter().enumerate() {
            for (stage, time) in times.into_iter().enumerate() {
                let delay = samples(time, rate).min(layout.section_line(section, stage).len);
                layout.delays[section][stage] = delay;
                layout.loop_samples += delay as f32;
            }
        }
        for (side, taps) in TAPS.into_iter().enumerate() {
            for (index, (section, stage, fraction, _)) in taps.into_iter().enumerate() {
                let time = SECTION_SECONDS[section][stage] * fraction;
                layout.taps[side][index] =
                    samples(time, rate).min(layout.section_line(section, stage).len);
            }
        }
        Some(layout)
    }

    #[inline(always)]
    fn section_line(&self, section: usize, stage: usize) -> Line {
        self.lines[FIRST_SECTION_LINE + 4 * section + stage]
    }
}
