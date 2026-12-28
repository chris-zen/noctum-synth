//! What the macros mean: laws from the 0 to 1 of a knob to hertz and seconds.

use noctum_core::{
    dsp::{
        exciter::{
            AdditiveExciter, AdditiveExciterSettings, ExciterEnvelopeSettings, FmExciterSettings,
            MalletExciterSettings, NoiseExciterSettings, SawExciterSettings, ToneSettings,
            WavetableExciterSettings,
        },
        parameter_smoother::{ParameterSmoother, smoothing_coefficient},
        resonator::{
            self, CombSettings, FilterPeak, FilterResonatorSettings, ModalObject, ModalSettings,
            TubeSettings, WaveguideStringSettings,
        },
    },
    math::F32,
};
use noctum_placement::control_rate;

use crate::{
    LOWEST_HZ,
    models::{
        AdditiveModel, CombModel, CombPolarity, FilterMode, FilterModel, FmModel, Models,
        PositionModel, SawModel, WavetableModel,
    },
    patch::{ExciterEngine, ModDestination, Patch, ResonatorEngine},
};

/// 60 dB as a natural logarithm of an amplitude.
const SIXTY_DECIBELS: f32 = 3.0 * core::f32::consts::LN_10;
const SMOOTHING_SECONDS: f32 = 0.005;
/// The same for the settings of one engine, which go further.
const MODEL_SMOOTHING_SECONDS: f32 = 0.02;
/// Time constant of the exciter's end after the key is released.
const EXCITER_RELEASE_SECONDS: f32 = 0.05;
/// How much of Colour the softest key takes away.
const SOFT_DULLNESS: f32 = 0.35;
const LONGEST_RING_SECONDS: f32 = 12.0;
const SHORTEST_RING_SECONDS: f32 = 0.05;
/// Where a resonator is struck, along its length: near the middle with a dull exciter
/// and near the end with a bright one.
const DULL_STRIKE_POSITION: f32 = 0.42;
const BRIGHT_STRIKE_POSITION: f32 = 0.18;
/// The ends of the travel of the strike, and of the pickup.
const MIDDLE_POSITION: f32 = 0.5;
const END_STRIKE_POSITION: f32 = 0.05;
const END_PICKUP_POSITION: f32 = 0.06;
/// Share of a knob in which what it brings in comes to its full level.
const ENTRANCE: f32 = 0.25;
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

/// Width of the narrowest pulse of the saw, in periods.
const NARROWEST_WIDTH: f32 = 0.06;
/// What is left of the grains of the noise at the lowest density: some for each
/// second.
const THINNEST_NOISE: f32 = 1.0 / 256.0;
/// Distance of the two copies of the wavetable at most.
const MOST_DETUNE_CENTS: f32 = 30.0;

/// What the heaviest mallet does over the usual one, and the usual one over the
/// lightest: how long it touches, how strong its blow is, and how slow it bounces
/// and rolls.
const HEAVY_CONTACT: f32 = 4.0;
const HEAVY_LEVEL: f32 = 1.5;
const HEAVY_SLOWNESS: f32 = 1.8;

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
/// root of the ratio, so that a resonator rings about as loud with a hard head as
/// with a soft one.
const BLOW_REFERENCE_SECONDS: f32 = 0.00015;
/// Blows of a bouncing mallet add up more in one resonance than in many.
const FILTER_BLOW_LEVEL: f32 = 0.75;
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

/// How far above the note the filter resonator's second resonance is at either end of
/// Structure, and how far up it stays for a high note.
const PEAK_RATIO: (f32, f32) = (2.0, 20.0);
const HIGHEST_PEAK_HZ: f32 = 14_000.0;
/// Highest quality of the second resonance at either end of Damping: from more
/// than any ring needs to none, a plain lowpass.
const PEAK_QUALITY: (f32, f32) = (10_000.0, 0.7);
/// How long the second resonance rings at either end of Brightness, as a share of
/// the ring of the note. Without that a strike would leave next to nothing of it
/// to hear, however loud it is.
const PEAK_RING: (f32, f32) = (0.03, 0.9);
/// Below 1, so that the ring grows sooner than the level and the slope do.
const PEAK_RING_CURVE: f32 = 0.6;
/// Level of the second filter at either end of Brightness.
const PEAK_LEVEL: (f32, f32) = (0.3, 1.6);
/// How much of the second filter the softest key takes away.
const SOFT_PEAK_LOSS: f32 = 0.7;
/// Level of the noise exciter in the filter resonator, before Colour takes away.
const FILTERED_NOISE_LEVEL: f32 = 1.5;
/// Level of the knock of a pluck with noise into the filter resonator.
const KNOCK_LEVEL: f32 = 0.6;

/// Ratios of the second comb to the first at even steps of Structure: in unison,
/// a little apart, a minor third, a fifth and an octave.
const COMB_RATIOS: [f32; 5] = [1.0, 1.004, 1.2, 1.5, 2.0];
/// Highest that the second comb goes above the note.
const HIGHEST_COMB_HZ: f32 = 14_000.0;

/// How far Tuning takes the second comb at most.
const COMB_TUNING_SEMITONES: f32 = 12.0;

/// Gain into the saturation after the filters at full Drive.
const MOST_DRIVE: f32 = 8.0;

/// Air in the tube at either end of Breath, over the usual.
const TUBE_AIR: (f32, f32) = (0.125, 3.0);

/// Flares of the tube at even steps of Structure: a bore that widens, a plain
/// cylinder and one that narrows, each more hollow than the one before. The
/// partials are harmonic at each of them.
const TUBE_FLARES: [f32; 3] = [3.0, 1.0, 1.0 / 3.0];
/// Scrape of a wave that drives the tube, whatever its bore: a wave may have
/// next to nothing at the few partials of a narrow one.
const TUBE_BREATH: f32 = 0.3;

/// Slowest and fastest LFO.
const LFO_HZ: (f32, f32) = (0.05, 30.0);
/// Shortest and longest time of the modulation envelope.
const ENVELOPE_SECONDS: (f32, f32) = (0.001, 10.0);
/// How far a full source takes the pitch at an amount of 1.
const PITCH_MOD_SEMITONES: f32 = 24.0;

/// The ends of the delay's time, in seconds.
pub(crate) const DELAY_SECONDS: (f32, f32) = (0.02, 2.0);
/// The most of an echo that comes again.
const MOST_DELAY_FEEDBACK: f32 = 0.9;
const DELAY_TONE_HZ: (f32, f32) = (500.0, 16_000.0);
const REVERB_DECAY_SECONDS: (f32, f32) = (0.3, 10.0);
const REVERB_TONE_HZ: (f32, f32) = (1_000.0, 12_000.0);

/// What the modulation matrix adds at one moment, by the place of a destination
/// in [`ModDestination::ALL`]. Zero leaves that one as it is.
pub(crate) type ModOffsets = [f32; ModDestination::ALL.len()];

/// The speed of the LFO at a rate from 0 to 1.
pub fn lfo_rate_hz(rate: f32) -> f32 {
    exponential(rate, LFO_HZ.0, LFO_HZ.1)
}

/// A time of the modulation envelope set from 0 to 1.
pub fn envelope_seconds(time: f32) -> f32 {
    exponential(time, ENVELOPE_SECONDS.0, ENVELOPE_SECONDS.1)
}

/// What a full source adds to the pitch at an `amount` from -1 to 1. Most of the
/// travel is for vibrato and small steps.
pub fn pitch_mod_semitones(amount: f32) -> f32 {
    PITCH_MOD_SEMITONES * amount * amount * amount
}

/// How far the modulator of the FM exciter is from its ratio at an `fm_fine` from -1
/// to 1.
pub fn fm_fine_semitones(fine: f32) -> f32 {
    fine * fine * fine
}

/// How far apart the two copies of the wavetable exciter are at a
/// `wavetable_detune` from 0 to 1.
pub fn wavetable_detune_cents(detune: f32) -> f32 {
    MOST_DETUNE_CENTS * detune * detune
}

/// How far the second comb is from the interval of Structure at a `comb_tuning`
/// from -1 to 1.
pub fn comb_tuning_semitones(tuning: f32) -> f32 {
    COMB_TUNING_SEMITONES * tuning * tuning * tuning
}

/// The time between echoes at a `delay_time` from 0 to 1, without clock sync.
pub fn delay_time_seconds(time: f32) -> f32 {
    exponential(time, DELAY_SECONDS.0, DELAY_SECONDS.1)
}

/// The gain of each repeat at a `delay_feedback` from 0 to 1.
pub fn delay_feedback(feedback: f32) -> f32 {
    MOST_DELAY_FEEDBACK * feedback.clamp(0.0, 1.0)
}

/// The corner of the lowpass on the echoes at a `delay_tone` from 0 to 1.
pub fn delay_tone_hz(tone: f32) -> f32 {
    exponential(tone, DELAY_TONE_HZ.0, DELAY_TONE_HZ.1)
}

/// The time the reverb takes to fall by 60 dB at a `reverb_decay` from 0 to 1.
pub fn reverb_decay_seconds(decay: f32) -> f32 {
    exponential(decay, REVERB_DECAY_SECONDS.0, REVERB_DECAY_SECONDS.1)
}

/// The corner of the lowpass in the reverb at a `reverb_tone` from 0 to 1.
pub fn reverb_tone_hz(tone: f32) -> f32 {
    exponential(tone, REVERB_TONE_HZ.0, REVERB_TONE_HZ.1)
}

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
    pub models: Models,
}

impl Macros {
    /// Moves the macros by the offsets of the matrix, within their range.
    pub(crate) fn modulate(&mut self, offsets: &ModOffsets) {
        let offset = |destination: ModDestination| offsets[destination as usize];
        let moved = |value: &mut f32, offset: f32| {
            if offset != 0.0 {
                *value = (*value + offset).clamp(0.0, 1.0);
            }
        };
        moved(&mut self.colour, offset(ModDestination::ExciterColour));
        moved(&mut self.shape, offset(ModDestination::ExciterShape));
        moved(&mut self.contour, offset(ModDestination::ExciterContour));
        moved(
            &mut self.brightness,
            offset(ModDestination::ResonatorBrightness),
        );
        moved(&mut self.damping, offset(ModDestination::ResonatorDamping));
        let structure = self.structure;
        moved(
            &mut self.structure,
            offset(ModDestination::ResonatorStructure),
        );
        if self.structure != structure {
            // By as much as the law says, so that nothing jumps where the
            // smoothed knob is still on its way.
            let step = stiffness_position(self.structure) - stiffness_position(structure);
            self.stiffness = (self.stiffness + step).clamp(0.0, 1.0);
        }
    }

    pub(crate) fn exciter_envelope(&self, frequency_hz: f32) -> ExciterEnvelopeSettings {
        let contour = self.contour;
        ExciterEnvelopeSettings {
            attack_seconds: 0.0005 + 0.15 * contour * contour * contour,
            decay_seconds: self.burst_seconds(frequency_hz),
            release_seconds: EXCITER_RELEASE_SECONDS,
            sustain: ((contour - 0.5) * 2.0).max(0.0),
        }
    }

    /// `resonator` is the engine that the saw drives.
    pub(crate) fn saw(&self, frequency_hz: f32, resonator: ResonatorEngine) -> SawExciterSettings {
        let SawModel { scrape, width } = self.models.exciter.saw;
        let usual = self.scrape(resonator);
        SawExciterSettings {
            frequency_hz,
            shape: self.shape,
            pulse: (width / ENTRANCE).min(1.0),
            width: exponential(width, 0.5, NARROWEST_WIDTH),
            tone: self.tone(frequency_hz),
            scrape: usual + scrape * (1.0 - usual),
        }
    }

    /// `resonator` is the engine that the operators drive. Velocity is left to the
    /// lowpass: a lower index is not a duller sound at every frequency.
    pub(crate) fn fm(&self, frequency_hz: f32, resonator: ResonatorEngine) -> FmExciterSettings {
        let tone = self.tone(frequency_hz);
        let FmModel { fine, feedback } = self.models.exciter.fm;
        FmExciterSettings {
            frequency_hz,
            ratio: transposed(
                between_steps(&FM_RATIOS, self.shape),
                fm_fine_semitones(fine),
            ),
            index: MOST_INDEX * self.colour * self.colour,
            feedback,
            scrape: self.scrape(resonator),
            // No boost: the index already makes the partials.
            tone: ToneSettings {
                treble: tone.treble.min(1.0),
                ..tone
            },
        }
    }

    /// `resonator` is the engine that the wavetable drives.
    pub(crate) fn wavetable(
        &self,
        frequency_hz: f32,
        resonator: ResonatorEngine,
    ) -> WavetableExciterSettings {
        let WavetableModel { bank, detune } = self.models.exciter.wavetable;
        WavetableExciterSettings {
            frequency_hz,
            bank: bank as usize,
            position: self.shape,
            detune: transposed(1.0, wavetable_detune_cents(detune) / 100.0),
            second: (detune / ENTRANCE).min(1.0),
            scrape: self.scrape(resonator),
            tone: self.tone(frequency_hz),
        }
    }

    /// `resonator` is the engine that the partials drive.
    pub(crate) fn additive(
        &self,
        frequency_hz: f32,
        resonator: ResonatorEngine,
    ) -> AdditiveExciterSettings {
        // Harmonic at 1, as the other engines are plain there.
        let stretched = 1.0 - self.shape;
        let AdditiveModel { partials, odd_even } = self.models.exciter.additive;
        let above_first = (AdditiveExciter::PARTIALS - 1) as f32;
        AdditiveExciterSettings {
            frequency_hz,
            inharmonicity: MOST_INHARMONICITY * stretched * stretched,
            partials: 1.0 + above_first * partials * partials * partials,
            balance: odd_even,
            scrape: self.scrape(resonator),
            tone: self.tone(frequency_hz),
        }
    }

    /// `resonator` is the engine that the mallet strikes.
    #[control_rate]
    pub(crate) fn mallet(
        &self,
        frequency_hz: f32,
        resonator: ResonatorEngine,
    ) -> MalletExciterSettings {
        let period = 1.0 / frequency_hz;
        let softest = (SOFTEST_CONTACT_PERIODS * period).min(SOFTEST_CONTACT_SECONDS);
        let hardest = (HARDEST_CONTACT_PERIODS * period)
            .max(HARDEST_CONTACT_SECONDS)
            .min(softest);
        let mut contact_seconds = exponential(self.colour, softest, hardest);
        let weight = self.models.exciter.mallet.weight;
        let (mut strength, mut slowness, mut longer) = (1.0, 1.0, 1.0);
        if weight != 0.0 {
            let usual = contact_seconds;
            contact_seconds = (usual * exponential(weight, 1.0, HEAVY_CONTACT))
                .clamp(HARDEST_CONTACT_SECONDS.min(softest), softest);
            longer = contact_seconds / usual;
            strength = exponential(weight, 1.0, HEAVY_LEVEL);
            slowness = exponential(weight, 1.0, HEAVY_SLOWNESS);
        }
        // A string takes in more of a longer blow: most of that is made up for.
        let string_level = if longer == 1.0 {
            STRING_BLOW_LEVEL
        } else {
            STRING_BLOW_LEVEL * F32(longer).powf(F32(-0.75)).as_f32()
        };
        let level = strength
            * match resonator {
                ResonatorEngine::String | ResonatorEngine::Comb | ResonatorEngine::Tube => {
                    string_level
                }
                ResonatorEngine::Filter => FILTER_BLOW_LEVEL * blow_level(contact_seconds),
                ResonatorEngine::Dry | ResonatorEngine::Modal => blow_level(contact_seconds),
            };
        // One blow, then more and more bounces, then a roll.
        let bounce = (2.0 * self.contour).min(1.0);
        let roll = ((self.contour - 0.5) * 2.0).max(0.0);
        let roll_hz = (ROLL_HZ.0 + roll * (ROLL_HZ.1 - ROLL_HZ.0)) / slowness;
        // Blows that come while the resonator still rings add up in it.
        let rung = roll_hz * self.ring_seconds(false) / (2.0 * SIXTY_DECIBELS);
        MalletExciterSettings {
            contact_seconds,
            level,
            longest_contact_seconds: (LONGEST_CONTACT_PERIODS * period)
                .min(SOFTEST_CONTACT_SECONDS),
            roughness: 1.0 - self.shape,
            rebound: MOST_REBOUND * bounce * F32(bounce).sqrt().as_f32(),
            bounce_seconds: BOUNCE_SECONDS * slowness,
            roll_hz,
            roll_speed: MOST_ROLL_SPEED * roll / F32(rung.max(1.0)).sqrt().as_f32(),
            highpass_hz: (MALLET_HIGHPASS_SHARE * frequency_hz).min(MOST_MALLET_HIGHPASS_HZ),
        }
    }

    fn scrape(&self, resonator: ResonatorEngine) -> f32 {
        match resonator {
            // The filters let every partial of a wave through that they reach.
            ResonatorEngine::Dry | ResonatorEngine::Filter => 0.0,
            // The tube weighs it by its air.
            ResonatorEngine::Tube => TUBE_BREATH,
            ResonatorEngine::String | ResonatorEngine::Modal | ResonatorEngine::Comb => {
                self.stiffness
            }
        }
    }

    /// Time constant of a burst of `exciter`, which a resonator makes up for.
    // A resonator asks for it while its macros move: what most exciters need stays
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

    /// A blow is a burst of its own, as long as it touches. The resonator does not
    /// change how long that is.
    #[inline(never)]
    #[control_rate]
    fn mallet_burst_seconds(&self, frequency_hz: f32) -> f32 {
        self.mallet(frequency_hz, ResonatorEngine::Modal)
            .contact_at(self.velocity)
    }

    pub(crate) fn noise(&self, frequency_hz: f32) -> NoiseExciterSettings {
        // A short burst of sparse grains would often hold none.
        let sparsest = (MIN_BURST_GRAINS / self.burst_seconds(frequency_hz)).max(200.0);
        let mut grains_per_second = exponential(self.shape, sparsest, 48_000.0);
        let density = self.models.exciter.noise.density;
        let is_thinned = density < 1.0;
        if is_thinned {
            grains_per_second *= exponential(density, THINNEST_NOISE, 1.0);
        }
        NoiseExciterSettings {
            grains_per_second,
            tone: self.tone(frequency_hz),
            strikes: is_thinned,
        }
    }

    /// `exciter` is the engine that drives the resonator.
    pub(crate) fn string(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> WaveguideStringSettings {
        let ring_seconds = self.ring_seconds(released);
        let PositionModel { strike, pickup } = self.models.resonator.string;
        WaveguideStringSettings {
            frequency_hz,
            cutoff_hz: self.string_cutoff_hz(frequency_hz, ring_seconds),
            dispersion_seconds: self.dispersion_seconds(frequency_hz),
            ring_seconds,
            driven_ring_seconds: self.ring_seconds(false),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
            strike_position: self.strike_position(strike),
            pickup: (pickup / ENTRANCE).min(1.0),
            pickup_position: pickup_position(pickup),
        }
    }

    pub(crate) fn modal(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> ModalSettings {
        let PositionModel { strike, pickup } = self.models.resonator.modal;
        ModalSettings {
            frequency_hz,
            object: self.structure * (ModalObject::ALL.len() - 1) as f32,
            ring_seconds: self.ring_seconds(released),
            driven_ring_seconds: self.ring_seconds(false),
            damping_slope: 1.2 - self.brightness,
            gain_slope: 1.0 - self.brightness,
            strike_position: self.strike_position(strike),
            pickup: (pickup / ENTRANCE).min(1.0),
            pickup_position: pickup_position(pickup),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
        }
    }

    /// Structure takes the second filter from the octave up over the harmonics;
    /// Brightness is how much of it is heard, and for how long.
    pub(crate) fn filter(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> FilterResonatorSettings {
        let highest = (HIGHEST_PEAK_HZ / frequency_hz).clamp(1.0, PEAK_RATIO.1);
        let ratio = exponential(self.structure, PEAK_RATIO.0.min(highest), highest);
        let peak_hz = ratio * frequency_hz;
        let bright = F32(self.brightness).powf(F32(PEAK_RING_CURVE)).as_f32();
        let ring_share = exponential(bright, PEAK_RING.0, PEAK_RING.1);
        let ring_of = |quality| quality * SIXTY_DECIBELS / (core::f32::consts::PI * peak_hz);
        let shortest = ring_of(PEAK_QUALITY.1);
        let longest = ring_of(exponential(self.damping, PEAK_QUALITY.0, PEAK_QUALITY.1));
        let peak_ring = |seconds: f32| (ring_share * seconds).max(shortest).min(longest);
        let ring_seconds = self.ring_seconds(released);
        let driven_ring_seconds = self.ring_seconds(false);
        let FilterModel { mode, drive } = self.models.resonator.filter;
        FilterResonatorSettings {
            peaks: [
                FilterPeak {
                    frequency_hz,
                    ring_seconds,
                    driven_ring_seconds,
                    level: 1.0,
                },
                FilterPeak {
                    frequency_hz: peak_hz,
                    ring_seconds: peak_ring(ring_seconds),
                    driven_ring_seconds: peak_ring(driven_ring_seconds),
                    // A resonance hides that a soft exciter is duller.
                    level: exponential(self.brightness, PEAK_LEVEL.0, PEAK_LEVEL.1)
                        * (1.0 - SOFT_PEAK_LOSS * (1.0 - self.velocity)),
                },
            ],
            treble: self.brightness * self.brightness,
            mode: match mode {
                FilterMode::Low => resonator::FilterMode::Low,
                FilterMode::Band => resonator::FilterMode::Band,
                FilterMode::High => resonator::FilterMode::High,
            },
            // Even steps of what is heard.
            drive: MOST_DRIVE * drive * (0.4 + 0.6 * drive),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
            noise_level: match exciter {
                ExciterEngine::Noise => {
                    FILTERED_NOISE_LEVEL * self.noise(frequency_hz).tone_level()
                }
                _ => 1.0,
            },
        }
    }

    /// Structure takes the second comb from the note up to its octave; Brightness
    /// and Damping do what they do to a string.
    pub(crate) fn comb(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> CombSettings {
        let ring_seconds = self.ring_seconds(released);
        let highest = (HIGHEST_COMB_HZ / frequency_hz).max(1.0);
        let CombModel { polarity, tuning } = self.models.resonator.comb;
        let interval = between_steps(&COMB_RATIOS, self.structure);
        CombSettings {
            frequency_hz,
            ratio: transposed(interval, comb_tuning_semitones(tuning))
                .min(highest)
                .max((LOWEST_HZ / frequency_hz).min(1.0)),
            inverts: polarity == CombPolarity::Negative,
            cutoff_hz: self.string_cutoff_hz(frequency_hz, ring_seconds),
            ring_seconds,
            driven_ring_seconds: self.ring_seconds(false),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
        }
    }

    /// Structure is the bore; Brightness and Damping do what they do to a string,
    /// and a damped tube takes more breath to speak.
    pub(crate) fn tube(
        &self,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
    ) -> TubeSettings {
        let ring_seconds = self.ring_seconds(released);
        TubeSettings {
            frequency_hz,
            flare: between_steps(&TUBE_FLARES, self.structure),
            cutoff_hz: self.string_cutoff_hz(frequency_hz, ring_seconds),
            ring_seconds,
            driven_ring_seconds: self.ring_seconds(false),
            burst_seconds: self.exciter_burst_seconds(frequency_hz, exciter),
            // The breath stops with the key. A wave has its own pitch, which a reed
            // would beat with.
            reed: match exciter {
                ExciterEngine::Noise if !released => 1.0,
                _ => 0.0,
            },
            air: self.tube_air(),
            stiffness: self.models.resonator.tube.reed,
        }
    }

    /// Over the usual one.
    fn tube_air(&self) -> f32 {
        let breath = self.models.resonator.tube.breath;
        if breath < 0.0 {
            exponential(-breath, 1.0, TUBE_AIR.0)
        } else if breath > 0.0 {
            exponential(breath, 1.0, TUBE_AIR.1)
        } else {
            1.0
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

    /// `strike` is that of the engine, from -1, the middle, to 1, the end.
    fn strike_position(&self, strike: f32) -> f32 {
        let usual =
            DULL_STRIKE_POSITION + self.colour * (BRIGHT_STRIKE_POSITION - DULL_STRIKE_POSITION);
        let goal = if strike > 0.0 {
            END_STRIKE_POSITION
        } else {
            MIDDLE_POSITION
        };
        usual + strike.abs() * (goal - usual)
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

/// How hard a strike of `exciter` knocks at the filter resonator: noise needs that
/// for a level to count on, less the more it is a breath.
pub(crate) fn filter_knock(exciter: ExciterEngine, contour: f32) -> f32 {
    match exciter {
        ExciterEngine::Noise => KNOCK_LEVEL * (1.0 - contour),
        _ => 0.0,
    }
}

/// Moves the macros towards those of the patch at the control rate, so that a
/// jump of a knob is a quick glide.
pub(crate) struct MacroSmoother {
    smoothers: [ParameterSmoother; 8],
    models: Models,
    model_share: f32,
}

impl MacroSmoother {
    pub(crate) fn new(control_rate: f32, patch: &Patch) -> Self {
        Self {
            smoothers: targets(patch)
                .map(|value| ParameterSmoother::new(value, control_rate, SMOOTHING_SECONDS)),
            models: models(patch),
            model_share: smoothing_coefficient(control_rate, MODEL_SMOOTHING_SECONDS),
        }
    }

    pub(crate) fn set_control_rate(&mut self, control_rate: f32) {
        for smoother in &mut self.smoothers {
            smoother.set_sample_rate(control_rate);
        }
        self.model_share = smoothing_coefficient(control_rate, MODEL_SMOOTHING_SECONDS);
    }

    pub(crate) fn snap(&mut self, patch: &Patch) {
        for (smoother, target) in self.smoothers.iter_mut().zip(targets(patch)) {
            smoother.snap(target);
        }
        self.models = models(patch);
    }

    /// Advances by one control update.
    pub(crate) fn advance(&mut self, patch: &Patch) {
        for (smoother, target) in self.smoothers.iter_mut().zip(targets(patch)) {
            smoother.next_toward(target);
        }
        self.models.approach(&models(patch), self.model_share);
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
            models: self.models,
        }
    }
}

fn models(patch: &Patch) -> Models {
    Models {
        exciter: patch.exciter.models,
        resonator: patch.resonator.models,
    }
}

/// In the order of the fields of [`Macros`].
fn targets(patch: &Patch) -> [f32; 8] {
    let Patch {
        exciter,
        resonator,
        play,
        ..
    } = patch;
    [
        exciter.colour,
        exciter.shape,
        exciter.contour,
        resonator.structure,
        stiffness_position(resonator.structure),
        resonator.brightness,
        resonator.damping,
        play.damper,
    ]
}

/// The allpass coefficient that `structure` asks of a low string, from 0 to 1.
/// A jump of the knob glides evenly in this, and clicks if it glides in the
/// knob itself.
fn stiffness_position(structure: f32) -> f32 {
    (MAX_STIFFNESS_SAMPLES + 1.0) * structure / (2.0 + (MAX_STIFFNESS_SAMPLES - 1.0) * structure)
}

/// The value at `position`, from 0 to 1 along `steps`. It dwells at each of them.
fn between_steps<const STEPS: usize>(steps: &[f32; STEPS], position: f32) -> f32 {
    let position = position.clamp(0.0, 1.0) * (STEPS - 1) as f32;
    let first = (position as usize).min(STEPS - 2);
    let way = position - first as f32;
    let eased = way * way * (3.0 - 2.0 * way);
    steps[first] + eased * (steps[first + 1] - steps[first])
}

/// Where a pickup is at a knob from 0, the end, to 1, the middle.
fn pickup_position(pickup: f32) -> f32 {
    END_PICKUP_POSITION + pickup * (MIDDLE_POSITION - END_PICKUP_POSITION)
}

/// `ratio`, and that many semitones above. It is exact for none.
fn transposed(ratio: f32, semitones: f32) -> f32 {
    if semitones == 0.0 {
        ratio
    } else {
        ratio * libm::exp2f(semitones / 12.0)
    }
}

/// Peak of a blow at anything but a string.
fn blow_level(contact_seconds: f32) -> f32 {
    F32(BLOW_REFERENCE_SECONDS / contact_seconds)
        .sqrt()
        .as_f32()
}

/// Seconds from one key to the next at a `play_glide` from 0 to 1.
pub fn glide_seconds(glide: f32) -> f32 {
    LONGEST_GLIDE_SECONDS * glide * glide
}

/// From `start` at 0 to `end` at 1 by equal ratios.
fn exponential(position: f32, start: f32, end: f32) -> f32 {
    start * F32(end / start).powf(F32(position)).as_f32()
}

/// Detune of the outermost voices of a unison stack at `unison_detune`, in cents.
pub fn unison_width_cents(unison_detune: f32) -> f32 {
    50.0 * unison_detune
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
        let [soft, hard] =
            [0.0, 1.0].map(|colour| at(colour).mallet(220.0, ResonatorEngine::Modal));
        assert!(soft.contact_seconds > 10.0 * hard.contact_seconds);
        assert_eq!(at(0.0).fm(220.0, ResonatorEngine::Dry).index, 0.0);
        assert!(at(1.0).fm(220.0, ResonatorEngine::Dry).index > 7.0);
    }

    #[test]
    fn contour_takes_the_mallet_from_one_blow_over_bounces_to_a_roll() {
        let [one, bouncing, rolling] = [0.0, 0.5, 1.0].map(|contour| {
            Macros {
                contour,
                ..macros()
            }
            .mallet(220.0, ResonatorEngine::String)
        });
        assert_eq!((one.rebound, one.roll_speed), (0.0, 0.0));
        assert_eq!((bouncing.rebound, bouncing.roll_speed), (MOST_REBOUND, 0.0));
        assert!(rolling.roll_speed > 0.2);
    }

    #[test]
    fn shape_goes_through_the_ratios_of_the_fm_operators() {
        for (step, ratio) in FM_RATIOS.into_iter().enumerate() {
            let shape = step as f32 / (FM_RATIOS.len() - 1) as f32;
            assert_eq!(between_steps(&FM_RATIOS, shape), ratio);
            // It dwells there.
            assert!((between_steps(&FM_RATIOS, shape + 0.01) - ratio).abs() < 0.02);
        }
    }

    #[test]
    fn shape_stretches_the_additive_partials_from_its_harmonic_end() {
        let at = |shape| {
            let macros = Macros { shape, ..macros() };
            macros.additive(220.0, ResonatorEngine::Dry).inharmonicity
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
    fn a_damper_shortens_the_ring_but_not_what_the_resonator_takes_in() {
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

    #[test]
    fn structure_takes_the_second_filter_over_the_harmonics() {
        let ratio = |structure, frequency_hz| {
            let macros = Macros {
                structure,
                ..macros()
            };
            let [note, peak] = macros
                .filter(frequency_hz, false, ExciterEngine::Saw)
                .peaks
                .map(|peak| peak.frequency_hz);
            assert_eq!(note, frequency_hz);
            peak / note
        };
        let [lowest, middle, highest] = [0.0, 0.5, 1.0].map(|structure| ratio(structure, 110.0));
        assert!((lowest / PEAK_RATIO.0 - 1.0).abs() < 0.01, "{lowest}");
        assert!((highest / PEAK_RATIO.1 - 1.0).abs() < 0.01, "{highest}");
        assert!(middle > 2.0 * lowest && highest > 2.0 * middle, "{middle}");
        // A high note has no room for all of them.
        assert!(ratio(1.0, 3_500.0) < 4.1);
    }

    #[test]
    fn brightness_makes_the_second_filter_louder_longer_and_less_steep() {
        let steps = [0.0, 0.25, 0.5, 0.75, 1.0].map(|brightness| {
            let macros = Macros {
                brightness,
                ..macros()
            };
            macros.filter(220.0, false, ExciterEngine::Mallet)
        });
        for pair in steps.windows(2) {
            let [dull, bright] = [0, 1].map(|index| pair[index].peaks[1]);
            assert!(bright.level > 1.3 * dull.level);
            assert!(bright.ring_seconds > 1.5 * dull.ring_seconds);
            assert!(pair[1].treble > pair[0].treble);
            assert_eq!(pair[0].peaks[0], pair[1].peaks[0]);
        }
    }

    #[test]
    fn damping_takes_the_second_filter_to_a_plain_lowpass() {
        let damped = Macros {
            damping: 1.0,
            brightness: 1.0,
            ..macros()
        };
        let peak = damped.filter(220.0, false, ExciterEngine::Saw).peaks[1];
        let quality =
            core::f32::consts::PI * peak.frequency_hz * peak.ring_seconds / SIXTY_DECIBELS;
        assert!((quality - PEAK_QUALITY.1).abs() < 0.05, "{quality}");
    }

    #[test]
    fn structure_goes_through_the_intervals_of_the_comb_and_the_bores_of_the_tube() {
        let at = |step: usize, steps: usize| Macros {
            structure: step as f32 / (steps - 1) as f32,
            ..macros()
        };
        for (step, ratio) in COMB_RATIOS.into_iter().enumerate() {
            let comb = at(step, COMB_RATIOS.len()).comb(220.0, false, ExciterEngine::Saw);
            assert_eq!(comb.ratio, ratio);
        }
        for (step, flare) in TUBE_FLARES.into_iter().enumerate() {
            let tube = at(step, TUBE_FLARES.len()).tube(220.0, false, ExciterEngine::Saw);
            assert!((tube.flare - flare).abs() < 1e-6, "{}", tube.flare);
        }
        // The octave of a high note would be too high.
        let high = at(4, 5).comb(10_000.0, false, ExciterEngine::Saw);
        assert!((high.ratio * 10_000.0 - HIGHEST_COMB_HZ).abs() < 1.0);
    }

    #[test]
    fn a_wave_scrapes_a_tube_and_only_held_noise_blows_it() {
        for structure in [0.0, 1.0] {
            let macros = Macros {
                structure,
                stiffness: stiffness_position(structure),
                ..macros()
            };
            assert_eq!(macros.saw(220.0, ResonatorEngine::Tube).scrape, TUBE_BREATH);
            // The tube itself weighs it by the breath.
            let mut blown = macros;
            blown.models.resonator.tube.breath = 1.0;
            assert_eq!(blown.saw(220.0, ResonatorEngine::Tube).scrape, TUBE_BREATH);
            assert_eq!(macros.saw(220.0, ResonatorEngine::Filter).scrape, 0.0);
            assert_eq!(macros.saw(220.0, ResonatorEngine::Comb).scrape, structure);
        }
        for exciter in ExciterEngine::ALL {
            let reed = |released| macros().tube(220.0, released, exciter).reed;
            let blown = exciter == ExciterEngine::Noise;
            assert_eq!(reed(false), f32::from(u8::from(blown)), "{exciter:?}");
            assert_eq!(reed(true), 0.0, "{exciter:?}");
        }
    }

    fn macros() -> Macros {
        MacroSmoother::new(1_500.0, &Patch::default()).value(1.0)
    }
}
