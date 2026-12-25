//! A periodic exciter: a saw that morphs to a triangle, through a lowpass.

use synth_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        effects::one_pole_coefficient,
        linear_ramp::LinearRamp,
        oscillator::analog_oscillator::{AnalogOscillator, Waveform},
    },
    math::{WideF32, vector::Vectorised},
    profiling::RenderContext,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SawExciterSettings {
    pub frequency_hz: f32,
    /// 0 is a saw, 1 a triangle.
    pub shape: f32,
    /// Corner of the lowpass, 6 dB per octave.
    pub cutoff_hz: f32,
}

pub struct SawExciter {
    sample_rate: f32,
    oscillator: AnalogOscillator<1>,
    shape: LinearRamp,
    lowpass: f32,
    lowpass_coefficient: f32,
    has_settings: bool,
}

impl SawExciter {
    pub fn new(sample_rate: f32) -> Self {
        let mut oscillator = AnalogOscillator::new(sample_rate);
        oscillator.set_waveform(Waveform::SawTri);
        Self {
            sample_rate,
            oscillator,
            shape: LinearRamp::new(0.0),
            lowpass: 0.0,
            lowpass_coefficient: 0.0,
            has_settings: false,
        }
    }

    /// Applies new settings; the shape moves over `ramp_samples`. The first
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
        self.lowpass_coefficient = one_pole_coefficient(settings.cutoff_hz, self.sample_rate);
        self.oscillator
            .set_frequency(Vectorised::<WideF32, 1>::splat(settings.frequency_hz));
        self.oscillator.set_shape(self.shape.value());
        self.oscillator.update_control(ctx);
    }

    #[audio_rate]
    pub fn next(&mut self, ctx: &mut RenderContext<'_>) -> f32 {
        if self.shape.is_moving() {
            // The morph changes the wave at once, so steps of it are audible.
            self.oscillator.set_shape(self.shape.next());
            self.oscillator.update_control(ctx);
        }
        let saw = self.oscillator.render_audio(ctx).output.lane(0);
        self.lowpass += self.lowpass_coefficient * (saw - self.lowpass);
        self.lowpass
    }
}
