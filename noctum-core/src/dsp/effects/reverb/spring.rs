//! A spring tank model: delay loops with strongly dispersive all-pass chains.
//!
//! A spring carries high frequencies more slowly than low ones, so every echo
//! comes back as a chirp. A chain of stretched first-order all-passes in each
//! loop reproduces that, after J. S. Abel et al., "Spring Reverb Emulation
//! Using Dispersive Allpass Filters in a Waveguide Structure", AES 2006.

use noctum_placement::audio_rate;

use crate::dsp::effects::{CachedOnePole, delay_line::clamp_stored_sample};

use super::{
    LayoutKey, ReverbSettings, decay_gain,
    delay_ring::{Line, Ring, RingState, place_lines, samples},
};

const SPRINGS: usize = 2;
const SPRING_SECONDS: [f32; SPRINGS] = [0.033, 0.041];
/// All-passes in each spring's chain.
const STAGES: usize = 40;
const DISPERSION: f32 = 0.62;
/// Highest frequency the springs carry: the chains' delay peaks here.
const TRANSITION_HZ: f32 = 4_300.0;
const MAX_STRETCH: usize = 12;
/// Corner of the high-pass on the input: springs carry little bass.
const LOW_CUT_HZ: f32 = 120.0;
/// How much of each spring reaches the opposite output.
const CROSS_MIX: f32 = 0.25;
const INPUT_GAIN: f32 = 0.25;
const OUTPUT_GAIN: f32 = 1.8;

/// Stereo spring reverb: the input, summed to mono, drives two springs of
/// different lengths, one per side. Each is a damped feedback delay with forty
/// stretched all-passes in the loop, so its echoes chirp and blur as a real
/// spring's do. It is an effect with a character of its own, not a room.
#[derive(Debug, Default)]
pub struct SpringReverb {
    layout: Layout,
    ring: RingState,
    /// Which of each stretched all-pass's states this frame uses.
    phase: usize,
    damping: CachedOnePole,
    low_cut: CachedOnePole,
    low: f32,
    tone: [f32; SPRINGS],
    gains: [f32; SPRINGS],
    gains_for: Option<u32>,
}

impl SpringReverb {
    /// Processes one frame. Returns `None`, so the caller bypasses the
    /// effect, when `buffer` is too short for the springs.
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
            for (gain, length) in self.gains.iter_mut().zip(self.layout.loop_samples) {
                *gain = decay_gain(length, settings.decay_seconds, sample_rate);
            }
        }
        let layout = &self.layout;
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        let low_cut = self.low_cut.coefficient(LOW_CUT_HZ, sample_rate);
        let (states, lines) = buffer.split_at_mut(layout.state_len());
        let mut ring = Ring::new(&mut lines[..layout.size], self.ring);
        // The states read before the first full turn of the phase are other
        // effects' samples.
        let primed = self.ring.written() >= layout.stretch;

        let mono = clamp_stored_sample((left + right) * 0.5) * INPUT_GAIN;
        self.low += (mono - self.low) * low_cut;
        let input = mono - self.low;

        let mut outputs = [0.0; SPRINGS];
        for spring in 0..SPRINGS {
            let line = layout.lines[spring];
            let delayed = ring.read(line, layout.delays[spring]);
            self.tone[spring] += (delayed - self.tone[spring]) * tone;
            // A wave inverts at each end of a spring.
            let mut value = clamp_stored_sample(input - self.tone[spring] * self.gains[spring]);
            let start = (spring * layout.stretch + self.phase) * STAGES;
            for state in &mut states[start..start + STAGES] {
                let held = if primed { *state } else { 0.0 };
                let output = DISPERSION * value + held;
                *state = value - DISPERSION * output;
                value = output;
            }
            ring.write(line, value);
            // Taken at the far end, so each side hears its own spring's time.
            outputs[spring] = self.tone[spring];
        }
        self.phase += 1;
        if self.phase == layout.stretch {
            self.phase = 0;
        }
        self.ring.advance(layout.size);
        Some((
            (outputs[0] + outputs[1] * CROSS_MIX) * OUTPUT_GAIN,
            (outputs[1] + outputs[0] * CROSS_MIX) * OUTPUT_GAIN,
        ))
    }

    /// Forgets the tail.
    pub fn clear(&mut self) {
        self.ring.clear();
        self.phase = 0;
        self.low = 0.0;
        self.tone = [0.0; SPRINGS];
        self.gains_for = None;
    }
}

/// The memory holds the all-passes' states and then the springs' delay lines.
#[derive(Clone, Copy, Debug, Default)]
struct Layout {
    key: Option<LayoutKey>,
    /// Samples each all-pass delays by, so the chains work below
    /// [`TRANSITION_HZ`].
    stretch: usize,
    size: usize,
    lines: [Line; SPRINGS],
    delays: [usize; SPRINGS],
    /// Delay round each loop at low frequencies, chain included.
    loop_samples: [f32; SPRINGS],
}

impl Layout {
    fn prepare(key: LayoutKey, sample_rate: f32) -> Option<Self> {
        let stretch = samples(0.5 / TRANSITION_HZ, sample_rate).min(MAX_STRETCH);
        let state_len = SPRINGS * stretch * STAGES;
        let capacity = key.buffer_len.checked_sub(state_len)?;
        let placement = place_lines(SPRING_SECONDS, sample_rate, capacity)?;
        let delays = core::array::from_fn(|spring| {
            samples(SPRING_SECONDS[spring], placement.rate).min(placement.lines[spring].len)
        });
        let chain = (STAGES * stretch) as f32 * (1.0 - DISPERSION) / (1.0 + DISPERSION);
        Some(Self {
            key: Some(key),
            stretch,
            size: placement.size,
            lines: placement.lines,
            delays,
            loop_samples: delays.map(|delay| delay as f32 + chain),
        })
    }

    fn state_len(&self) -> usize {
        SPRINGS * self.stretch * STAGES
    }
}
