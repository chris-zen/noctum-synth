//! Filter resonator: two saturating OTA low-pass filters side by side, each tuned so
//! that its resonance rings at a frequency for a time.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        effects::one_pole_coefficient,
        exciter::{Drive, Excitation, REFERENCE_SAMPLE_RATE},
        filter::OtaLite,
        linear_ramp::LinearRamp,
        resonator::{SIXTY_DECIBELS, rotation},
    },
    math::{F32, WideF32, vector::Vectorised},
};

const PEAKS: usize = 2;
/// Registers that hold a lane for each filter.
const REGISTERS: usize = PEAKS.div_ceil(WideF32::LANES);
/// Highest resonance, as a share of the sample rate.
const MAX_FREQUENCY: f32 = 0.4;
/// Level inside the filters over that outside: a loud note bends the OTAs a
/// little and an ordinary one hardly does, so it stays in tune.
const DRIVE: f32 = 0.5;
const OUTPUT_GAIN: f32 = 0.6;
/// As in the modal bank: a partial of a wave has less than noise has around a
/// resonance.
const TONAL_GAIN: f32 = 2.0;
/// Most of a held wave that enters, however little the filter resonates: what is
/// below the resonance passes at this level.
const MAX_HELD_GAIN: f32 = 2.0;
/// The same for a burst, which is over before it sounds loud.
const MAX_BURST_GAIN: f32 = 8.0;
/// The same for noise, of which less passes the lower the corner.
const MAX_NOISE_GAIN: f32 = 0.7;
/// A burst into a ring that is much shorter than this is soon over, so more of it
/// enters.
const SHORT_RING_SECONDS: f32 = 0.3;
/// Partials of a wave fall as their number grows: a filter tuned to the ratio `r`
/// takes in more of it by `r` to the power of this.
const TONAL_TILT: f32 = 0.75;
/// The least resonance that a filter is tuned to, as the share of the corner of
/// its stages at which it rings.
const MIN_RESONANCE: f32 = 0.45;

/// Time in which another mode fades in.
const MODE_FADE_SECONDS: f32 = 0.01;
/// Level after the filters that keeps its loudness whatever the drive.
const DRIVE_REFERENCE: f32 = 0.35;
/// Drive below which the plain sound is mixed in.
const FULL_DRIVE: f32 = 0.5;
/// Partials that the drive makes of a note at this frequency over the drive would
/// fold back too loud.
const CLEAN_DRIVE_HZ: f32 = 5_000.0;

type Lanes = Vectorised<WideF32, REGISTERS>;

/// What the filters let through beside their resonance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    /// What is below it.
    Low,
    /// What is around it.
    Band,
    /// What is above it.
    High,
}

impl FilterMode {
    /// Levels of the outputs of the four stages. With `y` for the last and `s` for
    /// a frequency over the corner, the one before is `(1 + s) y`, and so on, so
    /// that any powers of `s` up to the third can be had from them. At the
    /// resonance all are as loud, and none is opposite to another, so that a fade
    /// has no gap.
    const fn steep(self) -> [f32; 4] {
        match self {
            Self::Low => [0.0, 0.0, 0.0, 1.0],
            // -s²
            Self::Band => [0.0, -1.0, 2.0, -1.0],
            // s³
            Self::High => [1.0, -3.0, 3.0, -1.0],
        }
    }

    /// The same with a slope that is less steep above the resonance, at the level of
    /// the second stage: twice that of the last.
    const fn gentle(self) -> [f32; 4] {
        const TILT: f32 = core::f32::consts::SQRT_2;
        match self {
            Self::Low => [0.0, 1.0, 0.0, 0.0],
            Self::Band => [-1.0, 1.0, 0.0, 0.0],
            Self::High => [TILT, -2.0 * TILT, TILT, 0.0],
        }
    }
}

/// One of the two filters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterPeak {
    /// Where it resonates. It lets pass what is below.
    pub frequency_hz: f32,
    /// Seconds for the resonance to fall by 60 dB.
    pub ring_seconds: f32,
    /// The ring whose loss the excitation makes up for: that of the held note,
    /// also once a damper shortens `ring_seconds`.
    pub driven_ring_seconds: f32,
    pub level: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterResonatorSettings {
    /// The first is that of the note. Both have a slope of 24 dB per octave.
    pub peaks: [FilterPeak; PEAKS],
    /// How much of the second filter is heard after two of its four stages, from
    /// 0 to 1: a slope of 12 dB per octave, which lets more treble through.
    pub treble: f32,
    pub mode: FilterMode,
    /// Gain into a saturation after the filters, which leaves their tuning alone;
    /// 0 is none. High notes get less.
    pub drive: f32,
    /// Time constant of the bursts that drive the filters. A longer one adds up
    /// for longer, which they make up for.
    pub burst_seconds: f32,
    /// How much of a noise the filters take in. Noise that was made up for being
    /// narrow is too much for them, as they answer to a narrow part of it.
    pub noise_level: f32,
}

pub struct FilterResonator {
    sample_rate: f32,
    settings: Option<FilterResonatorSettings>,
    filters: OtaLite<REGISTERS>,
    /// What is left of the last knock, and its fall per sample.
    knock: f32,
    knock_fall: f32,
    /// Samples until `now` reaches `target`.
    ramp_remaining: u32,
    now: Coefficients,
    step: Coefficients,
    target: Coefficients,
    /// Out of the plain lowpass, or on the way back to it.
    is_shaped: bool,
    shaper: Shaper,
}

impl FilterResonator {
    /// Silent filters that need [`Self::set`] before they play.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            settings: None,
            filters: OtaLite::default(),
            knock: 0.0,
            knock_fall: 0.0,
            ramp_remaining: 0,
            now: Coefficients::ZERO,
            step: Coefficients::ZERO,
            target: Coefficients::ZERO,
            is_shaped: false,
            shaper: Shaper::new(),
        }
    }

    /// Applies new settings over the next `ramp_samples`; 0 jumps to them. The
    /// first settings always jump.
    #[control_rate]
    pub fn set(&mut self, settings: &FilterResonatorSettings, ramp_samples: u32) {
        if self.settings == Some(*settings) && ramp_samples > 0 {
            return;
        }
        let ramp_samples = self.settings.map_or(0, |_| ramp_samples);
        self.settings = Some(*settings);
        let note_hz = settings.peaks[0].frequency_hz;
        self.knock_fall = 1.0 - one_pole_coefficient(note_hz, self.sample_rate);
        let peaks = settings
            .peaks
            .map(|peak| Peak::new(&peak, settings, self.knock_fall, self.sample_rate));
        let lanes = |value: fn(&Peak) -> f32| Lanes::from_fn(|lane| value(&peaks[lane % PEAKS]));
        let treble = settings.treble.clamp(0.0, 1.0);
        self.target = Coefficients {
            stage: lanes(|peak| peak.stage),
            loop_gain: lanes(|peak| peak.loop_gain),
            tonal_burst: lanes(|peak| peak.tonal.burst),
            tonal_held: lanes(|peak| peak.tonal.held),
            noise_burst: lanes(|peak| peak.noise.burst),
            noise_held: lanes(|peak| peak.noise.held),
            knock: lanes(|peak| peak.knock),
            // Where it resonates, the second stage is twice as loud as the last.
            slopes: [1.0 - treble, 0.5 * treble],
        };
        if ramp_samples == 0 {
            self.now = self.target;
        } else {
            self.step = self.now.step_to(&self.target, 1.0 / ramp_samples as f32);
        }
        self.ramp_remaining = ramp_samples;
        self.is_shaped |= settings.mode != FilterMode::Low || settings.drive > 0.0;
        if self.is_shaped {
            let fade_samples = if ramp_samples == 0 {
                0
            } else {
                ramp_samples.max((MODE_FADE_SECONDS * self.sample_rate) as u32)
            };
            self.shaper.set(settings, ramp_samples, fade_samples);
        }
    }

    pub fn clear(&mut self) {
        self.filters.reset();
        self.knock = 0.0;
    }

    /// Strikes the filters with a short thud, 1 for one as loud as the other
    /// inputs make them.
    ///
    /// How far a burst of noise moves one narrow resonance is up to chance, by
    /// 20 dB and more. With a knock each strike has a level to count on.
    pub fn knock(&mut self, level: f32) {
        self.knock = level;
    }

    #[audio_rate]
    pub fn next(&mut self, excitation: Excitation) -> f32 {
        if self.ramp_remaining > 0 {
            self.ramp_remaining -= 1;
            if self.ramp_remaining == 0 {
                self.now = self.target;
            } else {
                self.now.advance(&self.step);
            }
        }
        let now = &self.now;
        let Excitation { tonal, noise } = excitation;
        let input = now.tonal_burst * Lanes::splat(tonal.burst)
            + now.tonal_held * Lanes::splat(tonal.held)
            + now.noise_burst * Lanes::splat(noise.burst)
            + now.noise_held * Lanes::splat(noise.held)
            + now.knock * Lanes::splat(self.knock);
        self.knock *= self.knock_fall;
        let taps = self.filters.four_pole_taps(input, now.loop_gain, now.stage);
        let [steep, gentle] = now.slopes;
        const { assert!(PEAKS == 2) };
        if self.is_shaped {
            let output = self.shaper.next(&taps, now.slopes);
            self.is_shaped = !self.shaper.is_plain();
            return output;
        }
        let [_, second, _, last] = taps;
        (OUTPUT_GAIN / DRIVE) * (last.lane(0) + steep * last.lane(1) + gentle * second.lane(1))
    }
}

/// The other modes, and the drive. The plain lowpass does without.
struct Shaper {
    mode: FilterMode,
    steep: [LinearRamp; 4],
    gentle: [LinearRamp; 4],
    drive: LinearRamp,
    make_up: LinearRamp,
    mix: LinearRamp,
    /// The input of the saturation at the sample before, and what its integral is
    /// there.
    before: [f32; 2],
}

impl Shaper {
    fn new() -> Self {
        let ramps = |levels: [f32; 4]| levels.map(LinearRamp::new);
        Self {
            mode: FilterMode::Low,
            steep: ramps(FilterMode::Low.steep()),
            gentle: ramps(FilterMode::Low.gentle()),
            drive: LinearRamp::new(0.0),
            make_up: LinearRamp::new(1.0),
            mix: LinearRamp::new(0.0),
            before: [0.0, 1.0],
        }
    }

    fn is_plain(&self) -> bool {
        self.mode == FilterMode::Low
            && self.mix.value() == 0.0
            && !self.mix.is_moving()
            && !self.steep[3].is_moving()
    }

    #[inline(never)]
    #[control_rate]
    fn set(&mut self, settings: &FilterResonatorSettings, ramp_samples: u32, fade_samples: u32) {
        let mode = settings.mode;
        if mode != self.mode || fade_samples == 0 {
            self.mode = mode;
            let levels = mode.steep().into_iter().chain(mode.gentle());
            let ramps = self.steep.iter_mut().chain(&mut self.gentle);
            for (ramp, level) in ramps.zip(levels) {
                ramp.set_target(level, fade_samples);
            }
        }
        let most = CLEAN_DRIVE_HZ / settings.peaks[0].frequency_hz;
        let drive = settings.drive.clamp(0.0, most);
        let reference = DRIVE_REFERENCE * drive;
        self.drive.set_target(drive, ramp_samples);
        self.make_up.set_target(
            F32(1.0 + reference * reference).sqrt().as_f32(),
            ramp_samples,
        );
        self.mix
            .set_target((drive / FULL_DRIVE).min(1.0), ramp_samples);
    }

    /// Out of line, so that the plain lowpass costs nothing more.
    #[inline(never)]
    #[audio_rate]
    fn next(&mut self, taps: &[Lanes; 4], slopes: [f32; 2]) -> f32 {
        let (mut note, mut steep, mut gentle) = (0.0, 0.0, 0.0);
        for ((tap, steep_level), gentle_level) in
            taps.iter().zip(&mut self.steep).zip(&mut self.gentle)
        {
            let steep_level = steep_level.next();
            note += steep_level * tap.lane(0);
            steep += steep_level * tap.lane(1);
            gentle += gentle_level.next() * tap.lane(1);
        }
        let clean = (OUTPUT_GAIN / DRIVE) * (note + slopes[0] * steep + slopes[1] * gentle);
        let mix = self.mix.next();
        let (drive, make_up) = (self.drive.next(), self.make_up.next());
        if mix == 0.0 {
            return clean;
        }
        // The saturation `x / sqrt(1 + x²)`, as the mean of the curve from one
        // sample to the next, which folds back less (Parker, Zavalishin and Le
        // Bivic): the difference of its integral, `sqrt(1 + x²)`, over that of `x`,
        // which comes to this.
        let input = drive * clean;
        let integral = F32(1.0 + input * input).sqrt().as_f32();
        let [input_before, integral_before] = self.before;
        self.before = [input, integral];
        let driven = (input + input_before) / (integral + integral_before);
        clean + mix * (make_up * driven / drive.max(1e-3) - clean)
    }
}

/// What the audio code reads, which moves in a straight line between settings.
#[derive(Clone, Copy)]
struct Coefficients {
    stage: Lanes,
    loop_gain: Lanes,
    tonal_burst: Lanes,
    tonal_held: Lanes,
    noise_burst: Lanes,
    noise_held: Lanes,
    knock: Lanes,
    /// Levels of the second filter after its last and its second stage.
    slopes: [f32; 2],
}

impl Coefficients {
    const ZERO: Self = Self {
        stage: Lanes::ZERO,
        loop_gain: Lanes::ZERO,
        tonal_burst: Lanes::ZERO,
        tonal_held: Lanes::ZERO,
        noise_burst: Lanes::ZERO,
        noise_held: Lanes::ZERO,
        knock: Lanes::ZERO,
        slopes: [0.0; 2],
    };

    fn step_to(&self, target: &Self, share: f32) -> Self {
        let lanes = |now: Lanes, target: Lanes| (target - now) * Lanes::splat(share);
        Self {
            stage: lanes(self.stage, target.stage),
            loop_gain: lanes(self.loop_gain, target.loop_gain),
            tonal_burst: lanes(self.tonal_burst, target.tonal_burst),
            tonal_held: lanes(self.tonal_held, target.tonal_held),
            noise_burst: lanes(self.noise_burst, target.noise_burst),
            noise_held: lanes(self.noise_held, target.noise_held),
            knock: lanes(self.knock, target.knock),
            slopes: core::array::from_fn(|i| share * (target.slopes[i] - self.slopes[i])),
        }
    }

    #[inline]
    fn advance(&mut self, step: &Self) {
        self.stage += step.stage;
        self.loop_gain += step.loop_gain;
        self.tonal_burst += step.tonal_burst;
        self.tonal_held += step.tonal_held;
        self.noise_burst += step.noise_burst;
        self.noise_held += step.noise_held;
        self.knock += step.knock;
        for (slope, step) in self.slopes.iter_mut().zip(step.slopes) {
            *slope += step;
        }
    }
}

/// The coefficients of one filter.
struct Peak {
    stage: f32,
    loop_gain: f32,
    tonal: Drive,
    noise: Drive,
    knock: f32,
}

impl Peak {
    fn new(
        peak: &FilterPeak,
        settings: &FilterResonatorSettings,
        knock_fall: f32,
        sample_rate: f32,
    ) -> Self {
        let frequency_hz = peak.frequency_hz.clamp(1.0, MAX_FREQUENCY * sample_rate);
        let loop_for = |ring_seconds| RingingLoop::new(frequency_hz, ring_seconds, sample_rate);
        let ringing = loop_for(peak.ring_seconds);
        let driven = if peak.driven_ring_seconds == peak.ring_seconds {
            ringing
        } else {
            loop_for(peak.driven_ring_seconds)
        };
        let loss = driven.loss;
        let burst_loss = loss + 1.0 / (settings.burst_seconds * sample_rate);
        let rate = REFERENCE_SAMPLE_RATE / sample_rate;
        // What the resonance settles at, or peaks at for a burst, is about the
        // same for all four, as in the modal bank, up to what passes below it.
        let level = DRIVE * peak.level;
        let note_hz = settings.peaks[0].frequency_hz;
        let tilt = F32((frequency_hz / note_hz).max(1.0))
            .powf(F32(TONAL_TILT))
            .as_f32();
        let short = F32(1.0 + SHORT_RING_SECONDS / settings.peaks[0].driven_ring_seconds.max(0.01))
            .sqrt()
            .as_f32();
        let tonal = |loss: f32, most: f32| {
            level * tilt * at_most(TONAL_GAIN * 2.0 * loss / driven.response, most)
        };
        let most_noise = F32(0.5 * REFERENCE_SAMPLE_RATE / frequency_hz)
            .sqrt()
            .as_f32();
        let noise = |loss: f32, most: f32| {
            let resonant = F32(loss * rate).sqrt().as_f32() / driven.response;
            settings.noise_level * level * at_most(resonant, most * most_noise)
        };
        // One over the sum of a knock as the resonance adds it up.
        let (_, cos, _) = rotation(frequency_hz, sample_rate);
        let spread = F32(1.0 + knock_fall * (knock_fall - 2.0 * cos))
            .sqrt()
            .as_f32();
        let knock = short * level * at_most(TONAL_GAIN * spread / driven.response, MAX_BURST_GAIN);
        Self {
            stage: ringing.stage,
            loop_gain: ringing.loop_gain,
            tonal: Drive {
                burst: short * tonal(burst_loss, MAX_BURST_GAIN),
                held: tonal(loss, MAX_HELD_GAIN),
            },
            noise: Drive {
                burst: short * noise(2.0 * burst_loss, MAX_BURST_GAIN),
                held: noise(loss, MAX_NOISE_GAIN),
            },
            knock,
        }
    }
}

/// Four equal stages in a loop, with one pair of poles where it should ring.
///
/// Stages with their corner at `g` and a loop gain `k` have their poles at
/// `(1 + s/g)^4 = -k`. The pair that resonates is at `s = g (c - 1 +- j c)`, with
/// `k = 4 c^4`: it rings at `g c` and falls at the rate `g (1 - c)`. So a pair at a
/// rate `d` and a frequency `w` needs `g = w + d` and `c = w / g`. The trapezoidal
/// stages map `z` to `s = (z - 1) / (z + 1)`, which turns the wanted turn and
/// loss per sample into `w` and `d` without an error of the tuning.
#[derive(Clone, Copy)]
struct RingingLoop {
    /// `g / (1 + g)`, the gain of a stage without its state.
    stage: f32,
    loop_gain: f32,
    /// What the ring loses per sample.
    loss: f32,
    /// Peak of the ring after an input of 1 for one sample.
    response: f32,
}

impl RingingLoop {
    #[control_rate]
    fn new(frequency_hz: f32, ring_seconds: f32, sample_rate: f32) -> Self {
        let loss = -libm::expm1f(-SIXTY_DECIBELS / (ring_seconds.max(1e-4) * sample_rate));
        let radius = 1.0 - loss;
        let (sin, cos, _) = rotation(frequency_hz, sample_rate);
        let scale = 1.0 + radius * (2.0 * cos + radius);
        let (turn, fall) = (2.0 * radius * sin, loss * (1.0 + radius));
        let share = (turn / (turn + fall)).max(MIN_RESONANCE);
        let corner = turn / (share * scale);
        let share2 = share * share;
        let loop_gain = 4.0 * share2 * share2;
        Self {
            stage: corner / (1.0 + corner),
            loop_gain,
            loss,
            // The residue of the pair of poles. The filter makes up for what its
            // loop takes from the bass, by a gain of `1 + k`.
            response: (1.0 + loop_gain) * turn
                / (share * 8.0 * core::f32::consts::SQRT_2 * share2 * share),
        }
    }
}

/// `gain` if it is small, and never more than `most`.
fn at_most(gain: f32, most: f32) -> f32 {
    gain * most / (gain + most)
}

#[cfg(test)]
mod tests {
    use crate::dsp::resonator::{
        ring_factor,
        testing::{SAMPLE_RATES, cents_off, strike},
    };

    use super::*;

    #[test]
    fn it_rings_in_tune_at_every_sample_rate() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [27.5, 110.0, 440.0, 1_760.0, 8_372.0, 14_000.0] {
                for ring_seconds in [0.2, 4.0] {
                    let mut filter = FilterResonator::new(sample_rate);
                    filter.set(&settings(frequency_hz, ring_seconds), 0);
                    let samples = strike(sample_rate, |input| filter.next(input));
                    let cents = cents_off(&samples, frequency_hz, sample_rate);
                    assert!(
                        cents.abs() <= 3.0,
                        "{sample_rate} {frequency_hz} Hz {ring_seconds} s: {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn it_rings_as_long_as_asked() {
        for frequency_hz in [55.0, 880.0, 7_000.0] {
            let mut filter = FilterResonator::new(48_000.0);
            filter.set(&settings(frequency_hz, 0.5), 0);
            let samples = strike(48_000.0, |input| filter.next(input));
            let peak = |from: usize| {
                samples[from..from + 960]
                    .iter()
                    .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
            };
            let decibels = 20.0 * libm::log10f(peak(24_000) / peak(12_000));
            assert!(
                (decibels + 30.0).abs() < 1.0,
                "{frequency_hz} Hz: {decibels} dB in 0.25 s"
            );
        }
    }

    /// What the input gains count on.
    #[test]
    fn it_knows_how_loud_an_input_makes_it_ring() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [55.0, 880.0, 7_000.0] {
                let ringing = RingingLoop::new(frequency_hz, 4.0, sample_rate);
                let mut filters = OtaLite::<REGISTERS>::default();
                let mut peak = 0.0_f32;
                for index in 0..4_800 {
                    let input = if index == 0 { 0.1 } else { 0.0 };
                    let output = filters.four_pole_taps(
                        Lanes::splat(input),
                        Lanes::splat(ringing.loop_gain),
                        Lanes::splat(ringing.stage),
                    )[3]
                    .lane(0);
                    // Past the poles that do not ring.
                    if index > 2_400 {
                        peak = peak.max(output.abs());
                    }
                }
                let fallen = ring_factor(2_400.0 / sample_rate, 4.0);
                let ratio = 10.0 * peak / (fallen * ringing.response);
                assert!(
                    (0.95..1.05).contains(&ratio),
                    "{frequency_hz} Hz at {sample_rate}: {ratio}"
                );
            }
        }
    }

    #[test]
    fn a_strike_is_as_loud_at_every_sample_rate() {
        let peaks = SAMPLE_RATES.map(|sample_rate| {
            let mut filter = FilterResonator::new(sample_rate);
            filter.set(&settings(220.0, 4.0), 0);
            strike(sample_rate, |input| filter.next(input))
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        });
        // The click lasts a whole number of samples, so not as long at each rate.
        for peak in peaks {
            assert!((peak / peaks[1] - 1.0).abs() < 0.15, "{peaks:?}");
        }
    }

    /// However loud, long and fast it is driven and tuned.
    #[test]
    fn it_stays_bounded_while_everything_jumps() {
        let mut random = 1_u32;
        let mut next = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 8) as f32 / (1 << 24) as f32
        };
        for sample_rate in SAMPLE_RATES {
            let mut filter = FilterResonator::new(sample_rate);
            let mut loudest = 0.0_f32;
            for _ in 0..4_000 {
                let peaks = [(); PEAKS].map(|()| FilterPeak {
                    frequency_hz: 8.0 * libm::exp2f(12.0 * next()),
                    ring_seconds: 20.0 * next() * next(),
                    driven_ring_seconds: 20.0 * next(),
                    level: 2.0 * next(),
                });
                let settings = FilterResonatorSettings {
                    peaks,
                    treble: next(),
                    mode: [FilterMode::Low, FilterMode::Band, FilterMode::High]
                        [(2.999 * next()) as usize],
                    drive: 8.0 * (2.0 * next() - 1.0).max(0.0),
                    burst_seconds: 0.001 + 0.2 * next(),
                    noise_level: next(),
                };
                filter.set(&settings, (64.0 * next()) as u32);
                let level = 8.0 * next();
                filter.knock(next());
                for _ in 0..64 {
                    let drive = Drive {
                        burst: level * next(),
                        held: level * next(),
                    };
                    let input = Excitation::tonal(2.0 * next() - 1.0, drive)
                        + Excitation::noise(2.0 * next() - 1.0, drive);
                    let output = filter.next(input);
                    assert!(output.is_finite());
                    loudest = loudest.max(output.abs());
                }
            }
            assert!(loudest < 100.0, "{loudest} at {sample_rate}");
        }
    }

    #[test]
    fn the_modes_take_what_is_below_or_above_and_are_as_loud_and_in_tune() {
        let play = |mode, input_hz: f32| {
            let mut filter = FilterResonator::new(48_000.0);
            let settings = FilterResonatorSettings {
                mode,
                ..settings(1_000.0, 0.05)
            };
            filter.set(&settings, 0);
            let drive = Drive {
                burst: 0.0,
                held: 0.05,
            };
            (0..48_000)
                .map(|index| {
                    let turn = (input_hz * index as f32 / 48_000.0) % 1.0;
                    filter.next(Excitation::tonal(
                        libm::sinf(core::f32::consts::TAU * turn),
                        drive,
                    ))
                })
                .skip(24_000)
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        };
        let [low, band, high] = [FilterMode::Low, FilterMode::Band, FilterMode::High]
            .map(|mode| [100.0, 1_000.0, 10_000.0].map(|hertz| play(mode, hertz)));
        for mode in [band, high] {
            assert!((mode[1] / low[1] - 1.0).abs() < 0.1, "{mode:?} {low:?}");
            assert!(mode[0] < 0.05 * low[0], "{mode:?} {low:?}");
        }
        assert!(band[2] > 10.0 * low[2] && high[2] > 5.0 * band[2]);

        for mode in [FilterMode::Band, FilterMode::High] {
            let mut filter = FilterResonator::new(48_000.0);
            let settings = FilterResonatorSettings {
                mode,
                drive: 8.0,
                ..settings(440.0, 4.0)
            };
            filter.set(&settings, 0);
            let samples = strike(48_000.0, |input| filter.next(input));
            let cents = cents_off(&samples, 440.0, 48_000.0);
            assert!(cents.abs() <= 3.0, "{mode:?}: {cents} cents");
        }
    }

    #[test]
    fn a_new_mode_and_the_drive_come_in_without_a_step() {
        let mut filter = FilterResonator::new(48_000.0);
        let base = settings(220.0, 1.0);
        let modes = [
            FilterMode::Low,
            FilterMode::High,
            FilterMode::Band,
            FilterMode::Low,
        ];
        let drive = Drive {
            burst: 0.0,
            held: 0.3,
        };
        let (mut before, mut steady, mut changing) = (0.0, 0.0_f32, 0.0_f32);
        for step in 0..6_000 {
            let changes = step >= 3_000;
            let settings = FilterResonatorSettings {
                mode: if changes {
                    modes[step / 5 % 4]
                } else {
                    FilterMode::Low
                },
                drive: if changes && step / 40 % 2 == 0 {
                    2.0
                } else {
                    0.0
                },
                ..base
            };
            filter.set(&settings, 32);
            for index in 0..32 {
                let turn = (220.0 * (step * 32 + index) as f64 / 48_000.0 % 1.0) as f32;
                let sine = libm::sinf(core::f32::consts::TAU * turn);
                let sample = filter.next(Excitation::tonal(sine, drive));
                let worst = if changes { &mut changing } else { &mut steady };
                if step > 1_000 {
                    *worst = worst.max((sample - before).abs());
                }
                before = sample;
            }
        }
        assert!(changing < 2.5 * steady, "{changing} {steady}");
    }

    /// Of a loud sine.
    #[test]
    fn the_drive_makes_partials_and_folds_little_back() {
        for (frequency_hz, sample_rate) in [110.0, 1_000.0, 3_000.0, 8_000.0, 14_000.0]
            .into_iter()
            .flat_map(|hertz| SAMPLE_RATES.map(|sample_rate| (hertz, sample_rate)))
        {
            // A whole number of periods in the stretch.
            const LENGTH: usize = 1 << 13;
            let periods =
                libm::roundf(frequency_hz * LENGTH as f32 / sample_rate / 2.0) * 2.0 + 1.0;
            let hertz = periods * sample_rate / LENGTH as f32;
            let mut shaper = Shaper::new();
            let driven = FilterResonatorSettings {
                drive: 8.0,
                ..settings(hertz, 1.0)
            };
            shaper.set(&driven, 0, 0);
            let zero = [Lanes::ZERO; 3];
            let mut samples = [0.0_f64; LENGTH];
            for index in 0..2 * LENGTH {
                let turn = (periods as usize * index % LENGTH) as f32 / LENGTH as f32;
                let level = 0.6 * DRIVE / OUTPUT_GAIN * libm::sinf(core::f32::consts::TAU * turn);
                let taps = [zero[0], zero[1], zero[2], Lanes::splat(level)];
                samples[index % LENGTH] = f64::from(shaper.next(&taps, [0.0; 2]));
            }
            let power = |bin: usize| {
                let step = core::f64::consts::TAU * bin as f64 / LENGTH as f64;
                let (mut real, mut imaginary) = (0.0, 0.0);
                for (index, sample) in samples.iter().enumerate() {
                    let (sin, cos) = libm::sincos(step * (index % LENGTH) as f64);
                    real += sample * cos;
                    imaginary += sample * sin;
                }
                2.0 * (real * real + imaginary * imaginary) / (LENGTH * LENGTH) as f64
            };
            let whole = samples.iter().map(|x| x * x).sum::<f64>() / LENGTH as f64;
            let harmonics: f64 = (1..)
                .map(|n| n * periods as usize)
                .take_while(|bin| *bin < LENGTH / 2)
                .map(power)
                .sum();
            let folded = 10.0 * libm::log10((whole - harmonics).max(1e-12) / whole);
            assert!(folded < -40.0, "{sample_rate} {hertz} Hz: {folded} dB");
            if hertz < 2_000.0 {
                assert!(power(3 * periods as usize) > 0.03 * whole);
            }
        }
    }

    fn settings(frequency_hz: f32, ring_seconds: f32) -> FilterResonatorSettings {
        let peak = FilterPeak {
            frequency_hz,
            ring_seconds,
            driven_ring_seconds: ring_seconds,
            level: 1.0,
        };
        FilterResonatorSettings {
            peaks: [peak, FilterPeak { level: 0.0, ..peak }],
            treble: 0.0,
            mode: FilterMode::Low,
            drive: 0.0,
            burst_seconds: 0.001,
            noise_level: 1.0,
        }
    }
}
