//! What the macros mean: laws from the 0 to 1 of a knob to hertz and seconds.

use synth_core::{
    dsp::{
        exciter::{ExciterEnvelopeSettings, NoiseExciterSettings, SawExciterSettings},
        parameter_smoother::ParameterSmoother,
        resonator::{ModalObject, ModalSettings, WaveguideStringSettings},
    },
    math::F32,
};

use crate::patch::Patch;

const SMOOTHING_SECONDS: f32 = 0.005;
/// Time constant of the exciter's end after the key is released.
const EXCITER_RELEASE_SECONDS: f32 = 0.05;
/// Longest a released body rings.
const RELEASED_RING_SECONDS: f32 = 0.4;
/// Bodies are struck a little off the quarter of their length.
const STRIKE_POSITION: f32 = 0.28;
/// The stiffness law was tuned as allpass coefficients at this sample rate.
const STIFFNESS_SAMPLE_RATE: f32 = 48_000.0;

/// The macros at one moment, on their way to those of the patch.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Macros {
    pub colour: f32,
    pub shape: f32,
    pub contour: f32,
    pub structure: f32,
    pub brightness: f32,
    pub damping: f32,
}

impl Macros {
    pub(crate) fn exciter_envelope(&self, frequency_hz: f32) -> ExciterEnvelopeSettings {
        let contour = self.contour;
        let burst = exponential(contour, 0.0015, 0.15);
        ExciterEnvelopeSettings {
            attack_seconds: 0.0005 + 0.15 * contour * contour * contour,
            // At least most of a period, so that it fills a low string.
            decay_seconds: burst.max(0.7 / frequency_hz),
            release_seconds: EXCITER_RELEASE_SECONDS,
            sustain: ((contour - 0.5) * 2.0).max(0.0),
        }
    }

    pub(crate) fn saw(&self, frequency_hz: f32) -> SawExciterSettings {
        SawExciterSettings {
            frequency_hz,
            shape: self.shape,
            cutoff_hz: self.exciter_cutoff_hz(),
        }
    }

    pub(crate) fn noise(&self) -> NoiseExciterSettings {
        NoiseExciterSettings {
            grains_per_second: exponential(self.shape, 200.0, 48_000.0),
            cutoff_hz: self.exciter_cutoff_hz(),
        }
    }

    pub(crate) fn string(&self, frequency_hz: f32, released: bool) -> WaveguideStringSettings {
        let stiffness = 0.9 * self.structure;
        WaveguideStringSettings {
            frequency_hz,
            // From one octave above the note to eight.
            cutoff_hz: frequency_hz * exponential(self.brightness, 2.0, 256.0),
            dispersion_seconds: (1.0 + stiffness) / (1.0 - stiffness) / STIFFNESS_SAMPLE_RATE,
            ring_seconds: self.ring_seconds(released),
        }
    }

    pub(crate) fn modal(&self, frequency_hz: f32, released: bool) -> ModalSettings {
        ModalSettings {
            frequency_hz,
            object: self.structure * (ModalObject::ALL.len() - 1) as f32,
            ring_seconds: self.ring_seconds(released),
            damping_slope: 1.2 - self.brightness,
            gain_slope: 1.0 - self.brightness,
            strike_position: STRIKE_POSITION,
        }
    }

    fn exciter_cutoff_hz(&self) -> f32 {
        exponential(self.colour, 100.0, 18_000.0)
    }

    fn ring_seconds(&self, released: bool) -> f32 {
        let held = exponential(self.damping, 12.0, 0.05);
        if released {
            held.min(RELEASED_RING_SECONDS)
        } else {
            held
        }
    }
}

/// Moves the macros towards those of the patch at the control rate, so that a
/// jump of a knob is a quick glide.
pub(crate) struct MacroSmoother {
    smoothers: [ParameterSmoother; 6],
}

impl MacroSmoother {
    pub(crate) fn new(control_rate: f32, patch: &Patch) -> Self {
        Self {
            smoothers: targets(patch)
                .map(|value| ParameterSmoother::new(value, control_rate, SMOOTHING_SECONDS)),
        }
    }

    pub(crate) fn set_control_rate(&mut self, control_rate: f32) {
        for smoother in &mut self.smoothers {
            smoother.set_sample_rate(control_rate);
        }
    }

    pub(crate) fn snap(&mut self, patch: &Patch) {
        for (smoother, target) in self.smoothers.iter_mut().zip(targets(patch)) {
            smoother.snap(target);
        }
    }

    /// Advances by one control update.
    pub(crate) fn advance(&mut self, patch: &Patch) {
        for (smoother, target) in self.smoothers.iter_mut().zip(targets(patch)) {
            smoother.next_toward(target);
        }
    }

    pub(crate) fn value(&self) -> Macros {
        let [colour, shape, contour, structure, brightness, damping] =
            self.smoothers.each_ref().map(ParameterSmoother::value);
        Macros {
            colour,
            shape,
            contour,
            structure,
            brightness,
            damping,
        }
    }
}

/// In the order of the fields of [`Macros`].
fn targets(patch: &Patch) -> [f32; 6] {
    let Patch { exciter, body } = patch;
    [
        exciter.colour,
        exciter.shape,
        exciter.contour,
        body.structure,
        body.brightness,
        body.damping,
    ]
}

/// From `start` at 0 to `end` at 1 by equal ratios.
fn exponential(position: f32, start: f32, end: f32) -> f32 {
    start * F32(end / start).powf(F32(position)).as_f32()
}
