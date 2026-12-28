//! The plate reverb of J. Dattorro, "Effect Design, Part 1: Reverberator and
//! Other Filters", J. Audio Eng. Soc. 45(9), 1997.

use noctum_placement::audio_rate;

use crate::dsp::effects::{CachedOnePole, delay_line::clamp_stored_sample};

use super::{
    LayoutKey, ReverbSettings, decay_gain,
    delay_ring::{Line, QuadratureLfo, Ring, RingState, place_lines, samples},
};

/// The paper gives every length in samples at this rate.
const PAPER_RATE_HZ: f32 = 29_761.0;
const PRE_DELAY: f32 = 298.0;
const INPUT_DIFFUSERS: [f32; 4] = [142.0, 107.0, 379.0, 277.0];
const INPUT_DIFFUSION: [f32; 4] = [0.75, 0.75, 0.625, 0.625];
/// Each half of the tank: modulated all-pass, delay, all-pass, delay.
const TANK: [[f32; 4]; 2] = [
    [672.0, 4453.0, 1800.0, 3720.0],
    [908.0, 4217.0, 2656.0, 3163.0],
];
const EXCURSION: f32 = 16.0;
const DECAY_DIFFUSION_1: f32 = 0.7;
const MODULATION_HZ: f32 = 1.0;
const MAX_DECAY: f32 = 0.98;
const INPUT_GAIN: f32 = 0.25;
const OUTPUT_GAIN: f32 = 1.32;
/// Pre-delay, four input diffusers and eight tank lines.
const LINES: usize = 13;
const FIRST_TANK_LINE: usize = 5;
/// The output taps of the paper's table 2: tank half, stage of that half
/// (delay, all-pass or delay), position and sign. Left, then right.
const TAPS: [[(usize, usize, f32, f32); 7]; 2] = [
    [
        (1, 1, 266.0, 1.0),
        (1, 1, 2974.0, 1.0),
        (1, 2, 1913.0, -1.0),
        (1, 3, 1996.0, 1.0),
        (0, 1, 1990.0, -1.0),
        (0, 2, 187.0, -1.0),
        (0, 3, 1066.0, -1.0),
    ],
    [
        (0, 1, 353.0, 1.0),
        (0, 1, 3627.0, 1.0),
        (0, 2, 1228.0, -1.0),
        (0, 3, 2673.0, 1.0),
        (1, 1, 2111.0, -1.0),
        (1, 2, 335.0, -1.0),
        (1, 3, 121.0, -1.0),
    ],
];
const TAP_GAIN: f32 = 0.6;

/// Stereo plate reverb: the input, summed to mono, passes a pre-delay and four
/// all-passes into a figure-of-eight tank of two modulated all-pass and delay
/// chains. Both outputs tap both halves, which gives a smooth, wide tail with
/// a fast, dense onset.
#[derive(Debug, Default)]
pub struct PlateReverb {
    layout: Layout,
    ring: RingState,
    lfo: QuadratureLfo,
    damping: CachedOnePole,
    tone: [f32; 2],
    decay: f32,
    decay_for: Option<u32>,
}

impl PlateReverb {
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
        if self.decay_for != Some(decay_bits) {
            self.decay_for = Some(decay_bits);
            // The decay gain is applied four times per trip round the tank.
            self.decay = decay_gain(
                self.layout.loop_samples * 0.25,
                settings.decay_seconds,
                sample_rate,
            )
            .min(MAX_DECAY);
        }
        let layout = &self.layout;
        let decay = self.decay;
        let decay_diffusion_2 = (decay + 0.15).clamp(0.25, 0.5);
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        let (sine, cosine) = self.lfo.next(layout.lfo_step);
        let sweeps = [sine, cosine];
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
                -INPUT_DIFFUSION[index],
            );
        }

        // Each half is fed by the end of the other.
        let ends = [1, 0].map(|half: usize| {
            let line = layout.tank_line(half, 3);
            ring.read(line, layout.tank_delays[half][3])
        });
        for half in 0..2 {
            let mut value = ring.allpass_fractional(
                layout.tank_line(half, 0),
                layout.tank_delays[half][0] as f32 + sweeps[half] * layout.excursion,
                input + ends[half] * decay,
                DECAY_DIFFUSION_1,
            );
            let first = layout.tank_line(half, 1);
            let delayed = ring.read(first, layout.tank_delays[half][1]);
            ring.write(first, value);
            self.tone[half] += (delayed - self.tone[half]) * tone;
            value = ring.allpass(
                layout.tank_line(half, 2),
                layout.tank_delays[half][2],
                self.tone[half] * decay,
                -decay_diffusion_2,
            );
            ring.write(layout.tank_line(half, 3), value);
        }

        let outputs: [f32; 2] = core::array::from_fn(|side| {
            let mut sum = 0.0;
            for (index, (half, stage, _, sign)) in TAPS[side].into_iter().enumerate() {
                sum += sign * ring.read(layout.tank_line(half, stage), layout.taps[side][index]);
            }
            sum * TAP_GAIN * OUTPUT_GAIN
        });
        self.ring.advance(layout.size);
        Some((outputs[0], outputs[1]))
    }

    /// Forgets the tail.
    pub fn clear(&mut self) {
        self.ring.clear();
        self.lfo = QuadratureLfo::default();
        self.tone = [0.0; 2];
        self.decay_for = None;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Layout {
    key: Option<LayoutKey>,
    size: usize,
    lines: [Line; LINES],
    diffuser_delays: [usize; 4],
    tank_delays: [[usize; 4]; 2],
    taps: [[usize; 7]; 2],
    excursion: f32,
    lfo_step: f32,
    /// Samples of delay once round both halves.
    loop_samples: f32,
}

impl Layout {
    fn prepare(key: LayoutKey, sample_rate: f32) -> Option<Self> {
        let mut seconds = [0.0; LINES];
        seconds[0] = PRE_DELAY / PAPER_RATE_HZ;
        for (index, length) in INPUT_DIFFUSERS.into_iter().enumerate() {
            seconds[1 + index] = length / PAPER_RATE_HZ;
        }
        for half in 0..2 {
            for (stage, length) in TANK[half].into_iter().enumerate() {
                // The modulated all-passes need room to sweep.
                let room = if stage == 0 { 2.0 * EXCURSION } else { 0.0 };
                seconds[FIRST_TANK_LINE + 4 * half + stage] = (length + room) / PAPER_RATE_HZ;
            }
        }
        let placement = place_lines(seconds, sample_rate, key.buffer_len)?;
        let rate = placement.rate / PAPER_RATE_HZ;
        let mut layout = Self {
            key: Some(key),
            size: placement.size,
            lines: placement.lines,
            excursion: EXCURSION * rate,
            lfo_step: QuadratureLfo::step(MODULATION_HZ, sample_rate),
            ..Self::default()
        };
        for (index, length) in INPUT_DIFFUSERS.into_iter().enumerate() {
            layout.diffuser_delays[index] = samples(length, rate).min(layout.lines[1 + index].len);
        }
        for half in 0..2 {
            for (stage, length) in TANK[half].into_iter().enumerate() {
                let delay = samples(length, rate).min(layout.tank_line(half, stage).len);
                layout.tank_delays[half][stage] = delay;
                layout.loop_samples += delay as f32;
            }
        }
        for (side, taps) in TAPS.into_iter().enumerate() {
            for (index, (half, stage, position, _)) in taps.into_iter().enumerate() {
                layout.taps[side][index] =
                    samples(position, rate).min(layout.tank_line(half, stage).len);
            }
        }
        Some(layout)
    }

    #[inline(always)]
    fn tank_line(&self, half: usize, stage: usize) -> Line {
        self.lines[FIRST_TANK_LINE + 4 * half + stage]
    }
}
