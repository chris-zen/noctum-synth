//! What the macros mean: laws from the 0 to 1 of a knob to hertz and seconds.

use synth_core::{
    dsp::{
        exciter::{
            AdditiveExciterSettings, ExciterEnvelopeSettings, FmExciterSettings,
            MalletExciterSettings, NoiseExciterSettings, SawExciterSettings, ToneSettings,
            WavetableExciterSettings,
        },
        parameter_smoother::ParameterSmoother,
        resonator::{ModalObject, ModalSettings, WaveguideStringSettings},
    },
    math::F32,
};

use crate::patch::{BodyEngine, ExciterEngine, Patch};

/// 60 dB as a natural logarithm of an amplitude.
const SIXTY_DECIBELS: f32 = 3.0 * core::f32::consts::LN_10;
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

/// How long the softest mallet touches: most of a period of the note, so that
/// its blow has little but the note, and no longer than this.
const SOFTEST_CONTACT_SECONDS: f32 = 0.008;
const SOFTEST_CONTACT_PERIODS: f32 = 0.8;
/// And the hardest: a big mallet for a low note cannot be as quick as a small
/// one, so it is no shorter than this share of a period either.
const HARDEST_CONTACT_SECONDS: f32 = 0.00012;
const HARDEST_CONTACT_PERIODS: f32 = 0.06;
/// Longest contact of a soft key, in periods: beyond, a blow would pass the
/// note by.
const LONGEST_CONTACT_PERIODS: f32 = 1.0;
/// Peak of a blow at a string, which takes in no more of a short one.
const STRING_BLOW_LEVEL: f32 = 1.2;
/// Elsewhere a blow of this length peaks at 1 and a shorter one higher, by the
/// root of the ratio, so that a body rings about as loud with a hard head as
/// with a soft one.
const BLOW_REFERENCE_SECONDS: f32 = 0.00015;
/// Speed a bouncing mallet keeps at most.
const MOST_REBOUND: f32 = 0.75;
/// Time in the air after a bounce at full speed.
const BOUNCE_SECONDS: f32 = 0.12;
/// Blows per second of a roll, from where it sets in to the end of Contour.
const ROLL_HZ: (f32, f32) = (8.0, 16.0);
/// Speed of the blows of the fullest roll, over that of the key.
const MOST_ROLL_SPEED: f32 = 0.6;
/// Share of the period of the note below which the mallet's highpass turns.
const MALLET_HIGHPASS_SHARE: f32 = 0.25;
const MOST_MALLET_HIGHPASS_HZ: f32 = 200.0;
/// The modulation index at full Colour, in radians.
const MOST_INDEX: f32 = 8.0;
/// Ratios of the FM operators at even steps of Shape: from two that clang,
/// Chowning's of a drum and a bell, to two that are the same.
const FM_RATIOS: [f32; 5] = [1.41, 3.5, 3.0, 2.0, 1.0];
/// Stretch of the additive partials at Shape 0, as the `B` of a stiff string:
/// the tenth is then more than half an octave above its harmonic.
const MOST_INHARMONICITY: f32 = 0.02;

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
            scrape: self.scrape(body),
        }
    }

    /// `body` is the engine that the operators drive. Velocity is left to the
    /// lowpass: a lower index is not a duller sound at every frequency.
    pub(crate) fn fm(&self, frequency_hz: f32, body: BodyEngine) -> FmExciterSettings {
        let tone = self.tone(frequency_hz);
        FmExciterSettings {
            frequency_hz,
            ratio: fm_ratio(self.shape),
            index: MOST_INDEX * self.colour * self.colour,
            scrape: self.scrape(body),
            // No boost: the index already makes the partials.
            tone: ToneSettings {
                treble: tone.treble.min(1.0),
                ..tone
            },
        }
    }

    /// `body` is the engine that the wavetable drives.
    pub(crate) fn wavetable(
        &self,
        frequency_hz: f32,
        body: BodyEngine,
    ) -> WavetableExciterSettings {
        WavetableExciterSettings {
            frequency_hz,
            position: self.shape,
            scrape: self.scrape(body),
            tone: self.tone(frequency_hz),
        }
    }

    /// `body` is the engine that the partials drive.
    pub(crate) fn additive(&self, frequency_hz: f32, body: BodyEngine) -> AdditiveExciterSettings {
        // Harmonic at 1, as the other engines are plain there.
        let stretched = 1.0 - self.shape;
        AdditiveExciterSettings {
            frequency_hz,
            inharmonicity: MOST_INHARMONICITY * stretched * stretched,
            scrape: self.scrape(body),
            tone: self.tone(frequency_hz),
        }
    }

    /// `body` is the engine that the mallet strikes.
    pub(crate) fn mallet(&self, frequency_hz: f32, body: BodyEngine) -> MalletExciterSettings {
        let period = 1.0 / frequency_hz;
        let softest = (SOFTEST_CONTACT_PERIODS * period).min(SOFTEST_CONTACT_SECONDS);
        let hardest = (HARDEST_CONTACT_PERIODS * period)
            .max(HARDEST_CONTACT_SECONDS)
            .min(softest);
        let contact_seconds = exponential(self.colour, softest, hardest);
        let level = match body {
            BodyEngine::String => STRING_BLOW_LEVEL,
            BodyEngine::Dry | BodyEngine::Modal => F32(BLOW_REFERENCE_SECONDS / contact_seconds)
                .sqrt()
                .as_f32(),
        };
        // One blow, then more and more bounces, then a roll.
        let bounce = (2.0 * self.contour).min(1.0);
        let roll = ((self.contour - 0.5) * 2.0).max(0.0);
        let roll_hz = ROLL_HZ.0 + roll * (ROLL_HZ.1 - ROLL_HZ.0);
        // Blows that come while the body still rings add up in it.
        let rung = roll_hz * self.ring_seconds(false) / (2.0 * SIXTY_DECIBELS);
        MalletExciterSettings {
            contact_seconds,
            level,
            longest_contact_seconds: (LONGEST_CONTACT_PERIODS * period)
                .min(SOFTEST_CONTACT_SECONDS),
            roughness: 1.0 - self.shape,
            rebound: MOST_REBOUND * bounce * F32(bounce).sqrt().as_f32(),
            bounce_seconds: BOUNCE_SECONDS,
            roll_hz,
            roll_speed: MOST_ROLL_SPEED * roll / F32(rung.max(1.0)).sqrt().as_f32(),
            highpass_hz: (MALLET_HIGHPASS_SHARE * frequency_hz).min(MOST_MALLET_HIGHPASS_HZ),
        }
    }

    fn scrape(&self, body: BodyEngine) -> f32 {
        match body {
            BodyEngine::Dry => 0.0,
            BodyEngine::String | BodyEngine::Modal => self.stiffness,
        }
    }

    /// Time constant of a burst of `exciter`, which a body makes up for.
    // A body asks for it while its macros move: what most exciters need stays
    // inline, and the mallet's stays out of their way.
    #[inline(always)]
    fn exciter_burst_seconds(&self, frequency_hz: f32, exciter: ExciterEngine) -> f32 {
        match exciter {
            ExciterEngine::Mallet => self.mallet_burst_seconds(frequency_hz),
            ExciterEngine::Saw
            | ExciterEngine::Noise
            | ExciterEngine::Fm
            | ExciterEngine::Wavetable
            | ExciterEngine::Additive => self.exciter_envelope(frequency_hz).burst_seconds(),
        }
    }

    /// A blow is a burst of its own, as long as it touches. The body does not
    /// change how long that is.
    #[inline(never)]
    fn mallet_burst_seconds(&self, frequency_hz: f32) -> f32 {
        self.mallet(frequency_hz, BodyEngine::Modal)
            .contact_at(self.velocity)
    }

    pub(crate) fn noise(&self, frequency_hz: f32) -> NoiseExciterSettings {
        // A short burst of sparse grains would often hold none.
        let sparsest = (MIN_BURST_GRAINS / self.burst_seconds(frequency_hz)).max(200.0);
        NoiseExciterSettings {
            grains_per_second: exponential(self.shape, sparsest, 48_000.0),
            tone: self.tone(frequency_hz),
        }
    }

    /// `exciter` is the engine that drives the body.
    pub(crate) fn string(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> WaveguideStringSettings {
        let ring_seconds = self.ring_seconds(released);
        WaveguideStringSettings {
            frequency_hz,
            cutoff_hz: self.string_cutoff_hz(frequency_hz, ring_seconds),
            dispersion_seconds: self.dispersion_seconds(frequency_hz),
            ring_seconds,
            driven_ring_seconds: self.ring_seconds(false),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
            strike_position: self.strike_position(),
        }
    }

    pub(crate) fn modal(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> ModalSettings {
        ModalSettings {
            frequency_hz,
            object: self.structure * (ModalObject::ALL.len() - 1) as f32,
            ring_seconds: self.ring_seconds(released),
            driven_ring_seconds: self.ring_seconds(false),
            damping_slope: 1.2 - self.brightness,
            gain_slope: 1.0 - self.brightness,
            strike_position: self.strike_position(),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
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

    /// Colour as a soft key leaves it: duller, as a soft strike of a mallet or a
    /// finger is. The mallet gets this from its contact instead.
    fn dulled_colour(&self) -> f32 {
        (self.colour - SOFT_DULLNESS * (1.0 - self.velocity)).max(0.0)
    }

    /// From the note alone to more treble than the exciter has by itself.
    fn tone(&self, frequency_hz: f32) -> ToneSettings {
        let colour = self.dulled_colour();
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

/// Shape as a ratio of the FM operators. It dwells at each of [`FM_RATIOS`].
fn fm_ratio(shape: f32) -> f32 {
    let position = shape.clamp(0.0, 1.0) * (FM_RATIOS.len() - 1) as f32;
    let first = (position as usize).min(FM_RATIOS.len() - 2);
    let way = position - first as f32;
    let eased = way * way * (3.0 - 2.0 * way);
    FM_RATIOS[first] + eased * (FM_RATIOS[first + 1] - FM_RATIOS[first])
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
        let noise = ExciterEngine::Noise;
        assert!(dull.string(220.0, false, noise).strike_position > 0.35);
        assert!(bright.string(220.0, false, noise).strike_position < 0.25);
        assert_eq!(
            bright.modal(220.0, false, noise).strike_position,
            bright.string(220.0, false, noise).strike_position
        );
    }

    #[test]
    fn colour_hardens_the_mallet_and_raises_the_index() {
        let at = |colour| Macros { colour, ..macros() };
        let [soft, hard] = [0.0, 1.0].map(|colour| at(colour).mallet(220.0, BodyEngine::Modal));
        assert!(soft.contact_seconds > 10.0 * hard.contact_seconds);
        assert_eq!(at(0.0).fm(220.0, BodyEngine::Dry).index, 0.0);
        assert!(at(1.0).fm(220.0, BodyEngine::Dry).index > 7.0);
    }

    #[test]
    fn contour_takes_the_mallet_from_one_blow_over_bounces_to_a_roll() {
        let [one, bouncing, rolling] = [0.0, 0.5, 1.0].map(|contour| {
            Macros {
                contour,
                ..macros()
            }
            .mallet(220.0, BodyEngine::String)
        });
        assert_eq!((one.rebound, one.roll_speed), (0.0, 0.0));
        assert_eq!((bouncing.rebound, bouncing.roll_speed), (MOST_REBOUND, 0.0));
        assert!(rolling.roll_speed > 0.2);
    }

    #[test]
    fn shape_goes_through_the_ratios_of_the_fm_operators() {
        for (step, ratio) in FM_RATIOS.into_iter().enumerate() {
            let shape = step as f32 / (FM_RATIOS.len() - 1) as f32;
            assert_eq!(fm_ratio(shape), ratio);
            // It dwells there.
            assert!((fm_ratio(shape + 0.01) - ratio).abs() < 0.02);
        }
    }

    #[test]
    fn shape_stretches_the_additive_partials_from_its_harmonic_end() {
        let at = |shape| {
            let macros = Macros { shape, ..macros() };
            macros.additive(220.0, BodyEngine::Dry).inharmonicity
        };
        assert_eq!(at(1.0), 0.0);
        assert!(at(0.5) > 0.001 && at(0.0) > 3.0 * at(0.5));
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
        let [low, middle] = [55.0, 261.6].map(|hz| {
            stiff
                .string(hz, false, ExciterEngine::Noise)
                .dispersion_seconds
        });
        assert!(low > 2.0 * middle, "{low} {middle}");
    }

    #[test]
    fn a_damper_shortens_the_ring_but_not_what_the_body_takes_in() {
        let choked = Macros {
            damper: 1.0,
            ..macros()
        };
        let (held, released) = (
            choked.modal(220.0, false, ExciterEngine::Noise),
            choked.modal(220.0, true, ExciterEngine::Noise),
        );
        assert!(released.ring_seconds < 0.1 * held.ring_seconds);
        assert_eq!(released.driven_ring_seconds, held.ring_seconds);
    }

    fn macros() -> Macros {
        MacroSmoother::new(1_500.0, &Patch::default()).value(1.0)
    }
}
