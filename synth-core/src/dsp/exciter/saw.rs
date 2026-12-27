//! A periodic exciter: a saw that morphs to a triangle, with the scrape of a bow.

use synth_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        WhiteNoise,
        exciter::{REFERENCE_SAMPLE_RATE, ToneSettings, tone::Tone},
        linear_ramp::LinearRamp,
        oscillator::analog_oscillator::{AnalogOscillator, Waveform},
    },
    math::{F32, WideF32, vector::Vectorised},
    profiling::RenderContext,
};

/// Brings the scrape to the level of the wave.
const SCRAPE_GAIN: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SawExciterSettings {
    pub frequency_hz: f32,
    /// 0 is a saw, 1 a triangle.
    pub shape: f32,
    pub tone: ToneSettings,
    /// Noise that comes and goes with the wave, from 0 to 1. The partials of a
    /// saw miss most modes of a body that is not harmonic; this sets them in
    /// motion too.
    pub scrape: f32,
}

/// A sample of the parts, which a resonator weighs apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SawSignal {
    pub wave: f32,
    pub scrape: f32,
}

pub struct SawExciter {
    sample_rate: f32,
    oscillator: AnalogOscillator<1>,
    shape: LinearRamp,
    tone: Tone,
    noise: WhiteNoise<1>,
    scrape: LinearRamp,
    scrape_tone: Tone,
    noise_gain: f32,
    has_settings: bool,
}

impl SawExciter {
    /// Seeds the scrape for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        let mut oscillator = AnalogOscillator::new(sample_rate);
        oscillator.set_waveform(Waveform::SawTri);
        Self {
            sample_rate,
            oscillator,
            shape: LinearRamp::new(0.0),
            tone: Tone::new(),
            noise: WhiteNoise::new_seeded(voice, 1),
            scrape: LinearRamp::new(0.0),
            scrape_tone: Tone::new(),
            // It spreads up to half the sample rate.
            noise_gain: SCRAPE_GAIN * F32(sample_rate / REFERENCE_SAMPLE_RATE).sqrt().as_f32(),
            has_settings: false,
        }
    }

    /// Applies new settings; all but the frequency and the corner move over `ramp_samples`. The first
    /// settings always jump.
    #[control_rate]
    pub fn set(
        &mut self,
        settings: &SawExciterSettings,
        ramp_samples: u32,
        ctx: &mut RenderContext<'_>,
    ) {
        let ramp_samples = if self.has_settings { ramp_samples } else { 0 };
        self.has_settings = true;
        self.shape.set_target(settings.shape, ramp_samples);
        self.scrape.set_target(settings.scrape, ramp_samples);
        for tone in [&mut self.tone, &mut self.scrape_tone] {
            tone.set(&settings.tone, self.sample_rate, ramp_samples);
        }
        self.oscillator
            .set_frequency(Vectorised::<WideF32, 1>::splat(settings.frequency_hz));
        self.oscillator.set_shape(self.shape.value());
        self.oscillator.update_control(ctx);
    }

    #[audio_rate]
    pub fn next(&mut self, ctx: &mut RenderContext<'_>) -> SawSignal {
        if self.shape.is_moving() {
            // The morph changes the wave at once, so steps of it are audible.
            self.oscillator.set_shape(self.shape.next());
            self.oscillator.update_control(ctx);
        }
        let saw = self.oscillator.render_audio(ctx).output.lane(0);
        let noise = self.noise_gain * self.noise.render_audio().lane(0);
        let scrape = self.scrape.next() * saw.abs() * noise;
        SawSignal {
            wave: self.tone.next(saw),
            scrape: self.scrape_tone.next(scrape),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::create_render_context;

    use super::*;

    #[test]
    fn a_scrape_comes_and_goes_with_the_wave() {
        let settings = SawExciterSettings {
            frequency_hz: 100.0,
            shape: 0.0,
            tone: ToneSettings {
                cutoff_hz: 5_000.0,
                treble: 1.0,
            },
            scrape: 1.0,
        };
        let powers = [0.0, 1.0].map(|scrape| {
            let mut saw = SawExciter::new_seeded(48_000.0, 0);
            let ctx = &mut create_render_context!();
            saw.set(&SawExciterSettings { scrape, ..settings }, 0, ctx);
            let (mut near_zero, mut near_peak) = (0.0_f32, 0.0_f32);
            for _ in 0..48_000 {
                let SawSignal { wave, scrape } = saw.next(ctx);
                if wave.abs() < 0.2 {
                    near_zero = near_zero.max(scrape.abs());
                } else if wave.abs() > 0.8 {
                    near_peak = near_peak.max(scrape.abs());
                }
            }
            (near_zero, near_peak)
        });
        assert_eq!(powers[0], (0.0, 0.0));
        let (near_zero, near_peak) = powers[1];
        assert!(near_peak > 0.5, "{near_peak}");
        assert!(near_zero < 0.5 * near_peak, "{near_zero} {near_peak}");
    }
}
