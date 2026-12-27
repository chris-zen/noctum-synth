//! What the macros mean: laws from the 0 to 1 of a knob to hertz and seconds.

use synth_core::{
    dsp::{
        exciter::{
            ExciterEnvelopeSettings, NoiseExciterSettings, SawExciterSettings, ToneSettings,
        },
        parameter_smoother::ParameterSmoother,
        resonator::{ModalObject, ModalSettings, WaveguideStringSettings},
    },
    math::F32,
};

use crate::patch::{BodyEngine, Patch};

const SMOOTHING_SECONDS: f32 = 0.005;
/// Time constant of the exciter's end after the key is released.
const EXCITER_RELEASE_SECONDS: f32 = 0.05;
/// How much of Colour the softest key takes away.
const SOFT_DULLNESS: f32 = 0.35;
const LONGEST_RING_SECONDS: f32 = 12.0;
const SHORTEST_RING_SECONDS: f32 = 0.05;
/// Where a body is struck, along its length: near the middle with a dull exciter
/// and near the end with a bright one.
const DULL_STRIKE_POSITION: f32 = 0.42;
const BRIGHT_STRIKE_POSITION: f32 = 0.18;
/// Longest glide between two keys.
const LONGEST_GLIDE_SECONDS: f32 = 2.0;
/// The stiffness law was tuned as allpass coefficients at this sample rate.
const STIFFNESS_SAMPLE_RATE: f32 = 48_000.0;
/// Most that each allpass of a middle C or higher holds back, in samples of that
/// rate.
const MAX_STIFFNESS_SAMPLES: f32 = 19.0;
/// Below this a string gets more, or its partials would hardly move: a bass
/// string is thick.
const THICK_STRING_HZ: f32 = 261.6;
/// The string takes no more than this share of a period per allpass.
const STIFF_PERIOD_SHARE: f32 = 8.0;
/// Fewest grains of noise in a burst, on average, so that no strike is silent.
const MIN_BURST_GRAINS: f32 = 8.0;

/// Corner of the exciter's lowpass at full Colour, for all but high notes. By then
/// it lets everything through and boosts what is above.
const BRIGHTEST_CUTOFF_HZ: f32 = 5_000.0;
const MOST_TREBLE: f32 = 3.0;
/// Partials around this number, or this frequency for a high note, ring as long
/// as Brightness says.
const BRIGHT_PARTIAL: f32 = 10.0;
const BRIGHT_PARTIAL_HZ: f32 = 8_000.0;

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
    pub damper: f32,
    /// That of the key, from 0 to 1. It is not smoothed.
    pub velocity: f32,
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

    /// `body` is the engine that the saw drives.
    pub(crate) fn saw(&self, frequency_hz: f32, body: BodyEngine) -> SawExciterSettings {
        SawExciterSettings {
            frequency_hz,
            shape: self.shape,
            tone: self.tone(frequency_hz),
            scrape: match body {
                BodyEngine::Dry => 0.0,
                BodyEngine::String | BodyEngine::Modal => self.stiffness,
            },
        }
    }

    pub(crate) fn noise(&self, frequency_hz: f32) -> NoiseExciterSettings {
        // A short burst of sparse grains would often hold none.
        let sparsest = (MIN_BURST_GRAINS / self.burst_seconds(frequency_hz)).max(200.0);
        NoiseExciterSettings {
            grains_per_second: exponential(self.shape, sparsest, 48_000.0),
            tone: self.tone(frequency_hz),
        }
    }

    pub(crate) fn string(&self, frequency_hz: f32, released: bool) -> WaveguideStringSettings {
        let ring_seconds = self.ring_seconds(released);
        WaveguideStringSettings {
            frequency_hz,
            cutoff_hz: self.string_cutoff_hz(frequency_hz, ring_seconds),
            dispersion_seconds: self.dispersion_seconds(frequency_hz),
            ring_seconds,
            driven_ring_seconds: self.ring_seconds(false),
            burst_seconds: self.exciter_envelope(frequency_hz).burst_seconds(),
            strike_position: self.strike_position(),
        }
    }

    pub(crate) fn modal(&self, frequency_hz: f32, released: bool) -> ModalSettings {
        ModalSettings {
            frequency_hz,
            object: self.structure * (ModalObject::ALL.len() - 1) as f32,
            ring_seconds: self.ring_seconds(released),
            driven_ring_seconds: self.ring_seconds(false),
            damping_slope: 1.2 - self.brightness,
            gain_slope: 1.0 - self.brightness,
            strike_position: self.strike_position(),
            burst_seconds: self.exciter_envelope(frequency_hz).burst_seconds(),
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
        let thickness = F32((THICK_STRING_HZ / frequency_hz).max(1.0))
            .powf(F32(0.75))
            .as_f32();
        let stiffest = (thickness * MAX_STIFFNESS_SAMPLES / STIFFNESS_SAMPLE_RATE)
            .min(1.0 / (STIFF_PERIOD_SHARE * frequency_hz))
            .max(flexible);
        // Back from `stiffness_position`.
        let share = 2.0 * self.stiffness
            / (MAX_STIFFNESS_SAMPLES + 1.0 - (MAX_STIFFNESS_SAMPLES - 1.0) * self.stiffness);
        flexible + share * (stiffest - flexible)
    }

    fn strike_position(&self) -> f32 {
        DULL_STRIKE_POSITION + self.colour * (BRIGHT_STRIKE_POSITION - DULL_STRIKE_POSITION)
    }

    /// From the note alone to more treble than the exciter has by itself. A soft
    /// key is duller, as a soft strike of a mallet or a finger is.
    fn tone(&self, frequency_hz: f32) -> ToneSettings {
        let colour = (self.colour - SOFT_DULLNESS * (1.0 - self.velocity)).max(0.0);
        let brightest = BRIGHTEST_CUTOFF_HZ.max(2.0 * frequency_hz);
        let open = (2.0 * colour - 1.0).max(0.0);
        ToneSettings {
            cutoff_hz: exponential(colour, frequency_hz, brightest),
            treble: MOST_TREBLE * open * open,
        }
    }

    /// The corner with which a high partial rings for a share of the time that
    /// the note does: from next to nothing to almost all of it.
    fn string_cutoff_hz(&self, frequency_hz: f32, ring_seconds: f32) -> f32 {
        const SIXTY_DECIBELS: f32 = 3.0 * core::f32::consts::LN_10;
        let share = exponential(self.brightness, 0.025, 0.9);
        let partial_hz = (BRIGHT_PARTIAL * frequency_hz)
            .min(BRIGHT_PARTIAL_HZ)
            .max(2.0 * frequency_hz);
        // Loss of power per period that this takes, beyond that of the note.
        let loss = 2.0 * SIXTY_DECIBELS * (1.0 / share - 1.0) / (ring_seconds * frequency_hz);
        let cutoff_hz = partial_hz / F32(libm::expm1f(loss.min(20.0))).sqrt().as_f32();
        cutoff_hz.max(2.0 * frequency_hz)
    }

    fn ring_seconds(&self, released: bool) -> f32 {
        let ring = |amount| exponential(amount, LONGEST_RING_SECONDS, SHORTEST_RING_SECONDS);
        let held = ring(self.damping);
        if released {
            held.min(ring(self.damper))
        } else {
            held
        }
    }
}

/// Moves the macros towards those of the patch at the control rate, so that a
/// jump of a knob is a quick glide.
pub(crate) struct MacroSmoother {
    smoothers: [ParameterSmoother; 8],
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

    pub(crate) fn value(&self, velocity: f32) -> Macros {
        let [
            colour,
            shape,
            contour,
            structure,
            stiffness,
            brightness,
            damping,
            damper,
        ] = self.smoothers.each_ref().map(ParameterSmoother::value);
        Macros {
            colour,
            shape,
            contour,
            structure,
            stiffness,
            brightness,
            damping,
            damper,
            velocity,
        }
    }
}

/// In the order of the fields of [`Macros`].
fn targets(patch: &Patch) -> [f32; 8] {
    let Patch {
        exciter,
        body,
        play,
    } = patch;
    [
        exciter.colour,
        exciter.shape,
        exciter.contour,
        body.structure,
        stiffness_position(body.structure),
        body.brightness,
        body.damping,
        play.damper,
    ]
}

/// The allpass coefficient that `structure` asks of a low string, from 0 to 1.
/// A jump of the knob glides evenly in this, and clicks if it glides in the
/// knob itself.
fn stiffness_position(structure: f32) -> f32 {
    (MAX_STIFFNESS_SAMPLES + 1.0) * structure / (2.0 + (MAX_STIFFNESS_SAMPLES - 1.0) * structure)
}

/// Seconds from one key to the next.
pub(crate) fn glide_seconds(glide: f32) -> f32 {
    LONGEST_GLIDE_SECONDS * glide * glide
}

/// From `start` at 0 to `end` at 1 by equal ratios.
fn exponential(position: f32, start: f32, end: f32) -> f32 {
    start * F32(end / start).powf(F32(position)).as_f32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_opens_into_a_treble_boost_and_moves_the_strike_to_the_end() {
        let at = |colour| Macros { colour, ..macros() };
        let (dull, bright) = (at(0.0), at(1.0));
        assert_eq!(dull.tone(220.0).cutoff_hz, 220.0);
        assert_eq!(dull.tone(220.0).treble, 0.0);
        assert!(bright.tone(220.0).treble > 1.5);
        assert!(dull.string(220.0, false).strike_position > 0.35);
        assert!(bright.string(220.0, false).strike_position < 0.25);
        assert_eq!(
            bright.modal(220.0, false).strike_position,
            bright.string(220.0, false).strike_position
        );
    }

    #[test]
    fn a_soft_key_is_duller() {
        let at = |velocity| Macros {
            velocity,
            ..macros()
        };
        let (soft, hard) = (at(0.1).tone(220.0), at(1.0).tone(220.0));
        assert!(soft.cutoff_hz < 0.8 * hard.cutoff_hz);
    }

    #[test]
    fn a_low_string_gets_stiffer_than_a_middle_one() {
        let stiff = Macros {
            stiffness: 1.0,
            ..macros()
        };
        let [low, middle] = [55.0, 261.6].map(|hz| stiff.string(hz, false).dispersion_seconds);
        assert!(low > 2.0 * middle, "{low} {middle}");
    }

    #[test]
    fn a_damper_shortens_the_ring_but_not_what_the_body_takes_in() {
        let choked = Macros {
            damper: 1.0,
            ..macros()
        };
        let (held, released) = (choked.modal(220.0, false), choked.modal(220.0, true));
        assert!(released.ring_seconds < 0.1 * held.ring_seconds);
        assert_eq!(released.driven_ring_seconds, held.ring_seconds);
    }

    fn macros() -> Macros {
        MacroSmoother::new(1_500.0, &Patch::default()).value(1.0)
    }
}
