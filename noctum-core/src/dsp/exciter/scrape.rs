//! The scrape of a periodic exciter: noise that comes and goes with its wave.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        WhiteNoise,
        exciter::{REFERENCE_SAMPLE_RATE, ToneSettings, tone::Tone},
        linear_ramp::LinearRamp,
    },
    math::F32,
};

/// Brings the scrape to the level of the wave.
const SCRAPE_GAIN: f32 = 2.0;

/// A sample of a periodic exciter, in the parts that a resonator weighs apart.
///
/// The partials of a wave miss most modes of a resonator that is not harmonic; the
/// scrape sets them in motion too.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrapedSignal {
    pub wave: f32,
    pub scrape: f32,
}

/// The saw has the same in its own code: sharing this struct cost it cycles.
pub(super) struct Scrape {
    noise: WhiteNoise<1>,
    noise_gain: f32,
    amount: LinearRamp,
    tone: Tone,
}

impl Scrape {
    /// `voice` and `role` seed the noise.
    pub(super) fn new_seeded(sample_rate: f32, voice: usize, role: usize) -> Self {
        Self {
            noise: WhiteNoise::new_seeded(voice, role),
            // It spreads up to half the sample rate.
            noise_gain: SCRAPE_GAIN * F32(sample_rate / REFERENCE_SAMPLE_RATE).sqrt().as_f32(),
            amount: LinearRamp::new(0.0),
            tone: Tone::new(),
        }
    }

    /// `amount` is from 0 to 1.
    #[control_rate]
    pub(super) fn set(
        &mut self,
        amount: f32,
        tone: &ToneSettings,
        sample_rate: f32,
        ramp_samples: u32,
    ) {
        self.amount.set_target(amount, ramp_samples);
        self.tone.set(tone, sample_rate, ramp_samples);
    }

    #[audio_rate]
    pub(super) fn next(&mut self, wave: f32) -> f32 {
        let noise = self.noise_gain * self.noise.render_audio().lane(0);
        self.tone.next(self.amount.next() * wave.abs() * noise)
    }
}
