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
/// Most that each allpass of a string holds back, in samples of that rate.
const MAX_STIFFNESS_SAMPLES: f32 = 19.0;
/// The string takes no more than this share of a period per allpass.
const STIFF_PERIOD_SHARE: f32 = 8.0;
/// Fewest grains of noise in a burst, on average, so that no strike is silent.
const MIN_BURST_GRAINS: f32 = 8.0;

/// The macros at one moment, on their way to those of the patch.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Macros {
    pub colour: f32,
    pub shape: f32,
    pub contour: f32,
    pub structure: f32,
    /// Structure as a string's allpasses move, which is what is smoothed: see
    /// [`stiffness_position`].
    pub stiffness: f32,
    pub brightness: f32,
    pub damping: f32,
}

impl Macros {
    pub(crate) fn exciter_envelope(&self, frequency_hz: f32) -> ExciterEnvelopeSettings {
        let contour = self.contour;
        ExciterEnvelopeSettings {
            attack_seconds: 0.0005 + 0.15 * contour * contour * contour,
            decay_seconds: self.burst_seconds(frequency_hz),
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

    pub(crate) fn noise(&self, frequency_hz: f32) -> NoiseExciterSettings {
        // A short burst of sparse grains would often hold none.
        let sparsest = (MIN_BURST_GRAINS / self.burst_seconds(frequency_hz)).max(200.0);
        NoiseExciterSettings {
            grains_per_second: exponential(self.shape, sparsest, 48_000.0),
            cutoff_hz: self.exciter_cutoff_hz(),
        }
    }

    pub(crate) fn string(&self, frequency_hz: f32, released: bool) -> WaveguideStringSettings {
        WaveguideStringSettings {
            frequency_hz,
            // From one octave above the note to eight.
            cutoff_hz: frequency_hz * exponential(self.brightness, 2.0, 256.0),
            dispersion_seconds: self.dispersion_seconds(frequency_hz),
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

    fn burst_seconds(&self, frequency_hz: f32) -> f32 {
        // At least most of a period, so that it fills a low string.
        exponential(self.contour, 0.0015, 0.15).max(0.7 / frequency_hz)
    }

    /// Even steps of this are even steps of what is heard. A high note has room
    /// for less, which the whole knob then covers.
    fn dispersion_seconds(&self, frequency_hz: f32) -> f32 {
        let flexible = 1.0 / STIFFNESS_SAMPLE_RATE;
        let stiffest = (MAX_STIFFNESS_SAMPLES / STIFFNESS_SAMPLE_RATE)
            .min(1.0 / (STIFF_PERIOD_SHARE * frequency_hz))
            .max(flexible);
        // Back from `stiffness_position`.
        let share = 2.0 * self.stiffness
            / (MAX_STIFFNESS_SAMPLES + 1.0 - (MAX_STIFFNESS_SAMPLES - 1.0) * self.stiffness);
        flexible + share * (stiffest - flexible)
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
    smoothers: [ParameterSmoother; 7],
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
        let [
            colour,
            shape,
            contour,
            structure,
            stiffness,
            brightness,
            damping,
        ] = self.smoothers.each_ref().map(ParameterSmoother::value);
        Macros {
            colour,
            shape,
            contour,
            structure,
            stiffness,
            brightness,
            damping,
        }
    }
}

/// In the order of the fields of [`Macros`].
fn targets(patch: &Patch) -> [f32; 7] {
    let Patch { exciter, body } = patch;
    [
        exciter.colour,
        exciter.shape,
        exciter.contour,
        body.structure,
        stiffness_position(body.structure),
        body.brightness,
        body.damping,
    ]
}

/// The allpass coefficient that `structure` asks of a low string, from 0 to 1.
/// A jump of the knob glides evenly in this, and clicks if it glides in the
/// knob itself.
fn stiffness_position(structure: f32) -> f32 {
    (MAX_STIFFNESS_SAMPLES + 1.0) * structure / (2.0 + (MAX_STIFFNESS_SAMPLES - 1.0) * structure)
}

/// From `start` at 0 to `end` at 1 by equal ratios.
fn exponential(position: f32, start: f32, end: f32) -> f32 {
    start * F32(end / start).powf(F32(position)).as_f32()
}
