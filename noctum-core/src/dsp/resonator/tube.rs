//! Tube resonator: a bore of two cylinders, closed by a reed at one end and open at the
//! other, as a digital waveguide (Smith; McIntyre, Schumacher and Woodhouse).

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        effects::{DelayLine, DelayLineState},
        exciter::Excitation,
        linear_ramp::LinearRamp,
        resonator::{
            feedback_loop::{
                FractionAllpass, InputGains, LENGTH_FADE_SECONDS, LoopLowpass, MAX_FREQUENCY,
                MAX_GLIDE, MIN_DELAY_SAMPLES, READ_MARGIN, delay_with_allpass, interpolated_delay,
                loop_feedback,
            },
            ring_factor, rotation,
        },
        soft_limit,
    },
    math::{F32, PI},
};

const OUTPUT_GAIN: f32 = 1.05;
/// Share of a held noise that is heard as such: the rest of the breath is what the
/// reed makes a tone of.
const AIR: f32 = 0.6;
/// The same where the bore is one cylinder. Its upper partials ring as long as the
/// note does, so with more breath one of them would by chance drown it.
const SINGLE_AIR: f32 = 0.15;
/// Shortest way through a cylinder and back, in samples, that is computed as such,
/// and shortest period. The bore of a higher note is one cylinder: interpolation
/// twice per round would soon damp it.
const SHORTEST_SECTION: f32 = 2.6;
const SHORTEST_PERIOD: f32 = 24.0;
/// Beyond these a wave would stay in one of the cylinders.
const FLARE_RANGE: (f32, f32) = (0.2, 5.0);
/// A wider bell than this counts as one with every partial where the bore is one
/// cylinder.
const WIDE_FLARE: f32 = 1.7;
/// Corner, as a share of the note, below which little enters: a single loop
/// with every partial would hold on to an offset.
const HIGHPASS_SHARE: f32 = 0.1;
/// A lower corner would be heard to settle after a short note.
const LOWEST_HIGHPASS_HZ: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TubeSettings {
    pub frequency_hz: f32,
    /// Cross-section of the outer half of the bore over that of the inner half.
    /// The partials are 1, 3, 5, 7 at 1; 1, 2, 4, 5, 7, 8 at 3; 1, 5, 7, 11 at 1/3;
    /// and not harmonic between those.
    pub flare: f32,
    /// Corner of the lowpass that a wave meets at the open end, no lower than the
    /// note.
    pub cutoff_hz: f32,
    /// Seconds for the fundamental to fall by 60 dB. Less with a cutoff close to
    /// the note, whose loss the bore cannot make up in full.
    pub ring_seconds: f32,
    /// The ring whose loss the excitation makes up for: that of the held note,
    /// also once a damper shortens `ring_seconds`.
    pub driven_ring_seconds: f32,
    /// Time constant of the bursts that drive the tube. A longer one adds up over
    /// more rounds, which the tube makes up for.
    pub burst_seconds: f32,
    /// How well the reed speaks, from 0 to 1. With a held noise as its breath it
    /// then sounds by itself, if the bore loses less than it adds, a few
    /// cents off the note at most. Set it to 0 for a tonal excitation, which would
    /// beat with that.
    pub reed: f32,
    /// How much of a held noise is heard as such, over what there is at 1.
    pub air: f32,
    /// From -1, a soft reed that little breath closes and that is reedy, over 0
    /// to 1, a stiff one that takes more breath and is purer.
    pub stiffness: f32,
}

pub struct TubeResonator {
    sample_rate: f32,
    /// How much of a fade between two lengths passes per sample.
    fade_step: f32,
    settings: Option<TubeSettings>,
    /// Settings that wait for the end of a fade, and the ramp to them.
    waiting: Option<(TubeTuning, u32)>,
    /// Waves on their way from the reed through the inner cylinder and back.
    inner: DelayLineState,
    /// The same from the step through the outer one.
    outer: DelayLineState,
    inner_delay: LinearRamp,
    outer_delay: LinearRamp,
    is_single: bool,
    old_path: Path,
    old_share: f32,
    lowpass: f32,
    lowpass_coefficient: LinearRamp,
    /// In the loop of a single cylinder.
    allpass: FractionAllpass,
    /// Of the open end, which turns the wave upside down.
    reflection: LinearRamp,
    /// What the inner cylinder keeps of a wave.
    inner_loss: LinearRamp,
    /// Of the step between the cylinders.
    scattering: LinearRamp,
    gains: InputGains<LinearRamp>,
    /// What the highpass takes away.
    offset: f32,
    offset_coefficient: f32,
    reed: Reed,
}

impl TubeResonator {
    /// A silent tube that needs [`Self::set`] before it plays.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            fade_step: 1.0 / (LENGTH_FADE_SECONDS * sample_rate),
            settings: None,
            waiting: None,
            inner: DelayLineState::default(),
            outer: DelayLineState::default(),
            inner_delay: LinearRamp::new(MIN_DELAY_SAMPLES),
            outer_delay: LinearRamp::new(MIN_DELAY_SAMPLES),
            is_single: false,
            old_path: Path::default(),
            old_share: 0.0,
            lowpass: 0.0,
            lowpass_coefficient: LinearRamp::new(1.0),
            allpass: FractionAllpass::new(),
            reflection: LinearRamp::new(0.0),
            inner_loss: LinearRamp::new(1.0),
            scattering: LinearRamp::new(0.0),
            gains: InputGains::default(),
            offset: 0.0,
            offset_coefficient: 0.0,
            reed: Reed::new(sample_rate),
        }
    }

    /// Delay memory, in samples, for notes down to `lowest_hz`. With less, low
    /// notes play sharp.
    pub fn memory_len(sample_rate: f32, lowest_hz: f32) -> usize {
        (sample_rate / lowest_hz) as usize + READ_MARGIN
    }

    /// Applies new settings over the next `ramp_samples`; 0 jumps to them. The
    /// first settings always jump. A large change of the lengths fades, and one
    /// that comes during such a fade waits for its end.
    #[control_rate]
    pub fn set(&mut self, settings: &TubeSettings, ramp_samples: u32) {
        if self.settings == Some(*settings) && ramp_samples > 0 {
            return;
        }
        let ramp_samples = self.settings.map_or(0, |_| ramp_samples);
        self.settings = Some(*settings);
        let tuning = TubeTuning::new(settings, self.sample_rate);
        self.waiting = None;
        if ramp_samples > 0 && self.old_share > 0.0 && self.jumps_to(&tuning) {
            self.waiting = Some((tuning, ramp_samples));
        } else {
            self.tune(&tuning, ramp_samples);
        }
    }

    /// Silences the tube. Its memory need not be cleared, and may have been used
    /// by something else in between.
    pub fn clear(&mut self) {
        self.inner.clear();
        self.outer.clear();
        self.lowpass = 0.0;
        self.allpass.clear();
        self.offset = 0.0;
        self.reed.clear();
    }

    /// Renders one sample. `memory` must be the same on every call until
    /// [`Self::clear`]; without enough of it the input passes unchanged.
    #[audio_rate]
    pub fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        let input = self.gains.next().of(excitation);
        self.offset += self.offset_coefficient * (input - self.offset);
        let input = input - self.offset;

        let (inner, outer) = memory.split_at_mut(memory.len() / 2);
        let (Some(mut inner), Some(mut outer)) = (
            DelayLine::new(inner, &mut self.inner),
            DelayLine::new(outer, &mut self.outer),
        ) else {
            return OUTPUT_GAIN * soft_limit(input);
        };
        let path = Path {
            inner_delay: self.inner_delay.next(),
            outer_delay: self.outer_delay.next(),
            is_single: self.is_single,
        };
        let (mut from_reed, mut at_end) = path.read(&inner, &outer);
        if self.old_share > 0.0 {
            let old = self.old_path.read(&inner, &outer);
            from_reed += self.old_share * (old.0 - from_reed);
            at_end = self.allpass.fade(
                (at_end, self.is_single),
                (old.1, self.old_path.is_single),
                self.old_share,
            );
            self.old_share = (self.old_share - self.fade_step).max(0.0);
        } else if self.is_single {
            at_end = self.allpass.next(at_end);
        }

        self.lowpass += self.lowpass_coefficient.next() * (at_end - self.lowpass);
        let reflected = self.reflection.next() * self.lowpass;
        // One multiplication scatters both waves at the step (Kelly-Lochbaum).
        let scattered = self.scattering.next() * (from_reed - reflected);
        outer.write(from_reed + scattered);
        let returned = self.inner_loss.next() * (reflected + scattered);

        let breath = excitation.noise.held.abs();
        let sample = soft_limit(input + returned + self.reed.next(returned, breath));
        inner.write(sample);
        if self.old_share == 0.0 && self.waiting.is_some() {
            self.tune_to_waiting();
        }
        OUTPUT_GAIN * sample
    }

    #[inline(never)]
    #[control_rate]
    fn tune_to_waiting(&mut self) {
        if let Some((tuning, ramp_samples)) = self.waiting.take() {
            self.tune(&tuning, ramp_samples);
        }
    }

    #[control_rate]
    fn tune(&mut self, tuning: &TubeTuning, ramp_samples: u32) {
        let path = tuning.path;
        let fades = ramp_samples > 0 && self.jumps_to(tuning);
        if fades {
            self.old_share = 1.0;
            self.old_path = Path {
                inner_delay: self.inner_delay.value(),
                outer_delay: self.outer_delay.value(),
                is_single: self.is_single,
            };
        } else if ramp_samples == 0 {
            self.old_share = 0.0;
        }
        let delay_samples = if fades { 0 } else { ramp_samples };
        self.inner_delay.set_target(path.inner_delay, delay_samples);
        self.outer_delay.set_target(path.outer_delay, delay_samples);
        // Two cylinders leave it as it was for the path before.
        if path.is_single && !self.is_single {
            self.allpass.start(tuning.allpass_coefficient, self.lowpass);
        } else if path.is_single {
            self.allpass
                .set_target(tuning.allpass_coefficient, ramp_samples);
        }
        self.is_single = path.is_single;
        self.lowpass_coefficient
            .set_target(tuning.lowpass_coefficient, ramp_samples);
        // Taken away within a control step, a wave would click.
        let fade_samples = if ramp_samples == 0 {
            0
        } else {
            ramp_samples.max((LENGTH_FADE_SECONDS * self.sample_rate) as u32)
        };
        self.reflection.set_target(tuning.reflection, fade_samples);
        self.inner_loss.set_target(tuning.inner_loss, fade_samples);
        self.scattering.set_target(tuning.scattering, fade_samples);
        self.gains.set_target(&tuning.gains, ramp_samples);
        self.offset_coefficient = tuning.offset_coefficient;
        self.reed
            .set(tuning.half_turn, tuning.reed_strength, fade_samples);
        self.reed.action = if path.is_single {
            Reed::SINGLE_ACTION
        } else {
            Reed::ACTION
        }
        .with_stiffness(tuning.stiffness);
    }

    fn jumps_to(&self, tuning: &TubeTuning) -> bool {
        let jumps = |delay: f32, current: f32| (delay - current).abs() > MAX_GLIDE * current;
        tuning.path.is_single != self.is_single
            || jumps(tuning.path.inner_delay, self.inner_delay.value())
            || jumps(tuning.path.outer_delay, self.outer_delay.value())
    }
}

/// How the waves get to the step and to the open end.
#[derive(Debug, Clone, Copy, Default)]
struct Path {
    inner_delay: f32,
    /// From the reed if the bore is a single cylinder, else from the step.
    outer_delay: f32,
    is_single: bool,
}

impl Path {
    /// The waves that come back from the reed to the step, and that arrive at the
    /// open end.
    #[inline(always)]
    fn read(&self, inner: &DelayLine<'_>, outer: &DelayLine<'_>) -> (f32, f32) {
        let end = if self.is_single { inner } else { outer };
        (
            inner.read_hermite(self.inner_delay),
            end.read_hermite(self.outer_delay),
        )
    }
}

/// The reed, which adds to the wave while there is breath.
///
/// The flow through it is that of the usual model up to the third order (Worman;
/// Kergomard): more than the bore loses for a small wave, less for a large one, so
/// that the sound settles at a level that follows the breath. A reed has mass, so
/// it follows the note and not the partials, or the tube would overblow by
/// chance.
struct Reed {
    follow: f32,
    /// Smoothed breath.
    pressure: f32,
    strength: LinearRamp,
    action: Action,
    /// Of the bandpass at the note, and its state.
    coefficients: [f32; 3],
    states: [f32; 2],
}

/// How a reed closes.
#[derive(Clone, Copy)]
struct Action {
    /// Size of the wave at which it no longer adds, with all the breath there is.
    opening: f32,
    /// How much more one half of the wave closes it: that makes even partials.
    bias: f32,
    /// How much it closes by the wave of the moment, which makes the third
    /// partial, ...
    by_wave: f32,
    /// ... and by the size of the wave, which makes none.
    by_size: f32,
    /// Breath with which it does half of what it can.
    half_pressure: f32,
}

impl Action {
    fn with_stiffness(self, stiffness: f32) -> Self {
        if stiffness == 0.0 {
            return self;
        }
        // Of the softest and the stiffest reed. `F32::powf` is too coarse
        // under `fast-math`: the note would be out of tune.
        let times = |softest: f32, stiffest: f32| {
            let end = if stiffness < 0.0 { softest } else { stiffest };
            (F32(stiffness.abs().min(1.0)) * F32(end).accurate_log2())
                .exp2()
                .as_f32()
        };
        // What it closes by less with the wave, it does by its size.
        let by_wave = self.by_wave * times(1.0, 0.3);
        Self {
            opening: self.opening * times(0.72, 1.6),
            bias: self.bias * times(1.8, 0.3),
            by_wave,
            by_size: self.by_size + 0.75 * (self.by_wave - by_wave),
            half_pressure: self.half_pressure * times(0.4, 2.0),
        }
    }
}

impl Reed {
    const ACTION: Action = Action {
        opening: 0.45,
        bias: 0.3,
        by_wave: 1.0,
        by_size: 0.0,
        half_pressure: Self::HALF_PRESSURE,
    };
    /// A single cylinder loses as little of the third partial as of the note, and
    /// would add it up until it drowned the note: most of the action is by size,
    /// weighed so that the note is as loud. A bias leaves an offset, which a loop
    /// with every partial would add up too.
    const SINGLE_ACTION: Action = Action {
        opening: 0.3,
        bias: 0.0,
        by_wave: 0.25,
        by_size: 0.75 * 0.75,
        half_pressure: Self::HALF_PRESSURE,
    };
    /// How much it adds to a small wave at most.
    const GAIN: f32 = 0.3;
    /// And at most this many times what the bore loses. What the bandpass leaves
    /// of the second resonance is then too little to make that one sound.
    const GAIN_OVER_LOSS: f32 = 25.0;
    /// Breath with which it does half of what it can.
    const HALF_PRESSURE: f32 = 0.5;
    /// Further out it stays shut.
    const SHUT: f32 = 1.5;
    /// Inverse of the quality of the bandpass.
    const WIDTH: f32 = 0.15;
    const FOLLOW_SECONDS: f32 = 0.015;

    fn new(sample_rate: f32) -> Self {
        Self {
            follow: -libm::expm1f(-1.0 / (Self::FOLLOW_SECONDS * sample_rate)),
            pressure: 0.0,
            strength: LinearRamp::new(0.0),
            action: Self::ACTION,
            coefficients: [0.0; 3],
            states: [0.0; 2],
        }
    }

    /// Its strength in a bore that loses `loss` per round.
    #[inline]
    fn strength(speaks: f32, loss: f32) -> f32 {
        speaks.clamp(0.0, 1.0) * Self::GAIN.min(Self::GAIN_OVER_LOSS * loss)
    }

    /// `half_turn` is the angle that the note turns in half a sample.
    #[inline]
    fn set(&mut self, half_turn: f32, strength: f32, ramp_samples: u32) {
        let (sin, cos) = F32(half_turn).accurate_sin_cos();
        let slope = sin.as_f32() / cos.as_f32();
        let first = 1.0 / (1.0 + slope * (slope + Self::WIDTH));
        self.coefficients = [first, slope * first, slope * slope * first];
        // It stood still without strength, and starts afresh.
        if self.strength.value() == 0.0 {
            self.clear();
        }
        self.strength.set_target(strength, ramp_samples);
    }

    fn clear(&mut self) {
        self.pressure = 0.0;
        self.states = [0.0; 2];
    }

    #[inline(always)]
    fn next(&mut self, wave: f32, breath: f32) -> f32 {
        let strength = self.strength.next();
        if strength == 0.0 {
            return 0.0;
        }
        self.pressure += self.follow * (breath - self.pressure);
        let [a1, a2, a3] = self.coefficients;
        let [first, second] = self.states;
        let input = wave - second;
        let band = a1 * first + a2 * input;
        let low = second + a2 * first + a3 * input;
        self.states = [2.0 * band - first, 2.0 * low - second];
        let action = &self.action;
        let blown = self.pressure / (self.pressure + action.half_pressure);
        let opening = action.opening * blown + 1e-6;
        let scale = Self::WIDTH / opening;
        let moved = (scale * band).clamp(-Self::SHUT, Self::SHUT);
        // The bandpass has the note a quarter of a turn later too. The squares of
        // the two add up to that of its size.
        let later = (scale * low).clamp(-Self::SHUT, Self::SHUT);
        let closed = moved * (action.bias + action.by_wave * moved)
            + action.by_size * (moved * moved + later * later);
        strength * blown * opening * moved * (1.0 - closed)
    }
}

/// What the settings come to at a sample rate.
#[derive(Clone, Copy)]
struct TubeTuning {
    path: Path,
    lowpass_coefficient: f32,
    allpass_coefficient: f32,
    reflection: f32,
    inner_loss: f32,
    scattering: f32,
    gains: InputGains<f32>,
    offset_coefficient: f32,
    half_turn: f32,
    reed_strength: f32,
    stiffness: f32,
}

impl TubeTuning {
    #[control_rate]
    fn new(settings: &TubeSettings, sample_rate: f32) -> Self {
        let frequency_hz = settings
            .frequency_hz
            .clamp(1.0, MAX_FREQUENCY * sample_rate);
        let period = sample_rate / frequency_hz;
        let (sin, _, angle) = rotation(frequency_hz, sample_rate);
        let lowpass = LoopLowpass::new(
            settings.cutoff_hz.max(frequency_hz),
            sample_rate,
            sin,
            angle,
        );
        let feedback_for = |round_samples: f32, ring_seconds| {
            loop_feedback(round_samples / sample_rate, ring_seconds, lowpass.gain)
        };

        let flare = settings.flare.clamp(FLARE_RANGE.0, FLARE_RANGE.1);
        // Both cylinders are as long, and the note turns by this angle in each: the
        // square of its tangent is the flare.
        let turn = libm::atanf(F32(flare).sqrt().as_f32());
        let section = turn / PI * period;
        let mut allpass_coefficient = 0.0;
        let (path, round_samples, feedback, inner_loss, sign, scattering);
        if period >= SHORTEST_PERIOD && section - lowpass.delay >= SHORTEST_SECTION {
            round_samples = 2.0 * section;
            sign = -1.0;
            scattering = (1.0 - flare) / (1.0 + flare);
            // Each cylinder takes its share of the loss, or a wave would stay in the
            // inner one when the outer one is damped. What the lowpass takes
            // beyond the share of the outer one, the inner one makes up for.
            feedback = feedback_for(section, settings.ring_seconds);
            let share = ring_factor(section / sample_rate, settings.ring_seconds);
            let kept = lowpass.gain * feedback / share;
            inner_loss = loop_feedback(section / sample_rate, settings.ring_seconds, kept);
            let inner_turn = turn_at_step(scattering, kept, 2.0 * turn);
            path = Path {
                inner_delay: interpolated_delay(inner_turn / angle, period, angle)
                    .max(MIN_DELAY_SAMPLES),
                outer_delay: interpolated_delay(section - lowpass.delay, period, angle),
                is_single: false,
            };
        } else {
            scattering = 0.0;
            let half = 0.5 * period;
            // Without room for half a period there is none either for a partial
            // that would tell the difference.
            (round_samples, sign) =
                if flare < WIDE_FLARE && half - lowpass.delay >= MIN_DELAY_SAMPLES + 0.5 {
                    (half, -1.0)
                } else {
                    (period, 1.0)
                };
            feedback = feedback_for(round_samples, settings.ring_seconds);
            inner_loss = 1.0;
            let delay;
            (delay, allpass_coefficient) = delay_with_allpass(round_samples - lowpass.delay, angle);
            path = Path {
                inner_delay: (0.5 * delay).max(MIN_DELAY_SAMPLES),
                outer_delay: delay.max(MIN_DELAY_SAMPLES),
                is_single: true,
            };
        }

        let driven = lowpass.gain * feedback_for(round_samples, settings.driven_ring_seconds);
        let mut gains = InputGains::new_for_share(
            1.0 - driven,
            settings.burst_seconds * sample_rate / round_samples,
            round_samples / period,
        );
        gains.noise_held *= if path.is_single { SINGLE_AIR } else { AIR };
        gains.noise_held *= settings.air;
        let highpass_hz = (HIGHPASS_SHARE * frequency_hz).max(LOWEST_HIGHPASS_HZ);
        Self {
            path,
            lowpass_coefficient: lowpass.coefficient,
            allpass_coefficient,
            reflection: sign * feedback,
            inner_loss,
            scattering,
            gains,
            offset_coefficient: -libm::expm1f(-core::f32::consts::TAU * highpass_hz / sample_rate),
            half_turn: 0.5 * angle,
            reed_strength: Reed::strength(
                settings.reed,
                1.0 - lowpass.gain * feedback * inner_loss,
            ),
            stiffness: settings.stiffness,
        }
    }
}

/// The angle by which the step and the outer cylinder turn the note, which turns by
/// `outer_turn` in there and back. `kept` is less than 1 if the open end takes more
/// of a wave than the ring asks for, which the inner cylinder makes up for.
#[control_rate]
fn turn_at_step(scattering: f32, kept: f32, outer_turn: f32) -> f32 {
    let (sin, cos) = F32(outer_turn).accurate_sin_cos();
    let (real, imaginary) = (-kept * cos.as_f32(), kept * sin.as_f32());
    libm::atan2f(imaginary, scattering + real)
        - libm::atan2f(scattering * imaginary, 1.0 + scattering * real)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::dsp::{
        exciter::Drive,
        resonator::testing::{SAMPLE_RATES, cents_off, strike},
        soft_limit::SOFT_LIMIT_CEILING,
    };

    use super::*;

    const LOWEST_HZ: f32 = 7.2;
    const HELD: Drive = Drive {
        burst: 0.0,
        held: 1.0,
    };
    /// The three bores with harmonic partials, and those halfway.
    const FLARES: [f32; 5] = [1.0 / 3.0, 0.6, 1.0, 1.8, 3.0];

    #[test]
    fn it_rings_in_tune_at_every_sample_rate_and_bore() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [
                27.5, 110.0, 440.0, 1_760.0, 2_600.0, 4_186.0, 7_000.0, 14_000.0,
            ] {
                for flare in FLARES {
                    let settings = TubeSettings {
                        flare,
                        ..settings(frequency_hz)
                    };
                    let samples = struck(&settings, sample_rate);
                    let cents = cents_off(&samples, frequency_hz, sample_rate);
                    assert!(
                        cents.abs() <= 3.0,
                        "{sample_rate} {frequency_hz} Hz, flare {flare}: {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn the_bore_decides_which_partials_there_are() {
        let sets: [(f32, &[f32], &[f32]); 3] = [
            (1.0 / 3.0, &[1.0, 5.0, 7.0], &[2.0, 3.0, 4.0]),
            (1.0, &[1.0, 3.0, 5.0, 7.0], &[2.0, 4.0, 6.0]),
            (3.0, &[1.0, 2.0, 4.0, 5.0], &[3.0, 6.0]),
        ];
        for (flare, present, missing) in sets {
            let settings = TubeSettings {
                flare,
                ..settings(220.0)
            };
            let samples = struck(&settings, 48_000.0);
            let level = |partial: &f32| amplitude(&samples, partial * 220.0);
            let weakest = present.iter().map(level).fold(f64::INFINITY, f64::min);
            let strongest = missing.iter().map(level).fold(0.0, f64::max);
            assert!(weakest > 10.0 * strongest, "{flare}: {weakest} {strongest}");
        }
    }

    #[test]
    fn it_rings_as_long_as_asked() {
        for frequency_hz in [55.0, 110.0, 880.0, 5_000.0] {
            for flare in FLARES {
                let samples = struck(
                    &TubeSettings {
                        flare,
                        ring_seconds: 1.0,
                        driven_ring_seconds: 1.0,
                        ..settings(frequency_hz)
                    },
                    48_000.0,
                );
                let level = |from: usize| amplitude(&samples[from..from + 4_800], frequency_hz);
                let decibels = 20.0 * libm::log10(level(24_000) / level(9_600));
                assert!(
                    (decibels + 18.0).abs() < 1.0,
                    "{frequency_hz} Hz, flare {flare}: {decibels} dB in 0.3 s"
                );
            }
        }
    }

    #[test]
    fn breath_makes_it_speak_in_tune_and_it_stops_with_the_breath() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [65.0, 220.0, 880.0, 3_000.0, 7_000.0] {
                for (flare, stiffness) in [1.0 / 3.0, 1.0, 3.0]
                    .into_iter()
                    .flat_map(|flare| [-1.0, 0.0, 1.0].map(|stiffness| (flare, stiffness)))
                {
                    // Low notes lose more per round than the reed adds with less.
                    let ring_seconds = (440.0_f32 / frequency_hz).clamp(0.5, 2.0);
                    let [(alone, _), (blown, after)] = [0.0, 1.0].map(|reed| {
                        let settings = TubeSettings {
                            flare,
                            reed,
                            stiffness,
                            ring_seconds,
                            driven_ring_seconds: ring_seconds,
                            ..settings(frequency_hz)
                        };
                        blow(&settings, sample_rate)
                    });
                    let name = std::format!(
                        "{sample_rate} {frequency_hz} Hz, flare {flare}, stiffness {stiffness}"
                    );
                    let cents = cents_off(&blown, frequency_hz, sample_rate);
                    assert!(cents.abs() <= 6.0, "{name}: {cents} cents");
                    // In short stretches, over which a few cents do not count.
                    let note = |samples: &[f32]| {
                        let hertz = frequency_hz * 48_000.0 / sample_rate;
                        let stretches = samples.as_chunks::<4_800>().0.iter();
                        stretches.map(|part| amplitude(part, hertz)).sum::<f64>()
                    };
                    assert!(
                        note(&blown) > 1.2 * note(&alone),
                        "{name}: {} {}",
                        note(&blown),
                        note(&alone)
                    );
                    assert!(after < 0.003, "{name}: {after} after the breath");
                }
            }
        }
    }

    /// The loop is bounded by its limiter, so a blow-up would be a tube that
    /// stays at it, or that never falls silent.
    #[test]
    fn long_random_runs_stay_bounded_and_end_in_silence() {
        for sample_rate in SAMPLE_RATES {
            for seed in 0..6 {
                let mut random = Random(seed);
                let mut tube = TubeResonator::new(sample_rate);
                let mut memory = memory(sample_rate);
                let mut settings = settings(220.0);
                let mut drive = Excitation::default();
                let mut turn = 0.0_f32;
                let mut loudest = 0.0_f32;
                // Two minutes of control steps of 32 samples.
                for step in 0..(120.0 * sample_rate) as usize / 32 {
                    if random.next() < 0.02 {
                        let ends = |x: f32| (2.0 * x - 0.5).clamp(0.0, 1.0);
                        settings = TubeSettings {
                            frequency_hz: 7.2 * libm::exp2f(11.0 * random.next()),
                            flare: 0.1 * libm::powf(100.0, ends(random.next())),
                            cutoff_hz: 20.0 * libm::exp2f(12.0 * random.next()),
                            ring_seconds: 0.01 * libm::powf(2_000.0, ends(random.next())),
                            driven_ring_seconds: 0.01 * libm::powf(2_000.0, ends(random.next())),
                            burst_seconds: 0.0001 * libm::powf(5_000.0, random.next()),
                            reed: ends(random.next()),
                            air: 3.0 * random.next(),
                            stiffness: 2.0 * ends(random.next()) - 1.0,
                        };
                        let mut level = || 2.0 * ends(random.next());
                        drive = Excitation {
                            tonal: Drive {
                                burst: level(),
                                held: level(),
                            },
                            noise: Drive {
                                burst: level(),
                                held: level(),
                            },
                        };
                    }
                    tube.set(&settings, 32);
                    for _ in 0..32 {
                        turn = (turn + settings.frequency_hz / sample_rate) % 1.0;
                        let (saw, noise) = (2.0 * turn - 1.0, 2.0 * random.next() - 1.0);
                        let input = Excitation {
                            tonal: drive.tonal.scaled(saw),
                            noise: drive.noise.scaled(noise),
                        };
                        let sample = tube.next(input, &mut memory);
                        assert!(sample.is_finite(), "{sample_rate} {seed} step {step}");
                        loudest = loudest.max(sample.abs());
                    }
                }
                assert!((0.1..=OUTPUT_GAIN * SOFT_LIMIT_CEILING).contains(&loudest));
                // The reed is still there, but no breath.
                settings.ring_seconds = 0.5;
                settings.reed = 1.0;
                tube.set(&settings, 32);
                let mut tail = 0.0;
                for index in 0..(3.0 * sample_rate) as usize {
                    let sample = tube.next(Excitation::default(), &mut memory);
                    if index as f32 > 2.8 * sample_rate {
                        tail = f32::max(tail, sample.abs());
                    }
                }
                assert!(tail < 1e-5, "{sample_rate} {seed}: {tail} {settings:?}");
            }
        }
    }

    #[test]
    fn a_change_of_length_or_bore_does_not_click() {
        let changes = [
            ((110.0, 1.0), (165.0, 1.0)),
            ((165.0, 3.0), (110.0, 3.0)),
            ((110.0, 1.0), (111.0, 1.0)),
            ((110.0, 1.0 / 3.0), (110.0, 3.0)),
            // From two cylinders to one, and back.
            ((1_900.0, 1.0), (3_000.0, 1.0)),
            ((3_000.0, 3.0), (1_900.0, 3.0)),
        ];
        for (from, to) in changes {
            let mut tube = TubeResonator::new(48_000.0);
            let mut memory = memory(48_000.0);
            let dull = |(frequency_hz, flare)| TubeSettings {
                flare,
                cutoff_hz: 2.0 * frequency_hz,
                ..settings(frequency_hz)
            };
            tube.set(&dull(from), 0);
            let samples: Vec<f32> = (0..48_000)
                .map(|index| {
                    if index == 40_000 {
                        tube.set(&dull(to), 32);
                    }
                    let turn = core::f32::consts::TAU * from.0 * index as f32 / 48_000.0;
                    let drive = HELD.scaled(0.5);
                    tube.next(Excitation::tonal(libm::sinf(turn), drive), &mut memory)
                })
                .collect();
            let step = |range: core::ops::Range<usize>| {
                samples[range]
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).abs())
                    .fold(0.0_f32, f32::max)
            };
            let (before, change) = (step(30_000..40_000), step(39_999..41_000));
            assert!(
                change < 2.5 * before,
                "{from:?} to {to:?}: {change}, {before}"
            );
        }
    }

    /// A change that comes during the fade of another must not be lost.
    #[test]
    fn a_change_during_a_fade_follows_it() {
        let mut tube = TubeResonator::new(48_000.0);
        let mut memory = memory(48_000.0);
        tube.set(&settings(110.0), 0);
        tube.set(&settings(300.0), 32);
        tube.next(Excitation::default(), &mut memory);
        tube.set(&settings(700.0), 32);
        for _ in 0..480 {
            tube.next(Excitation::default(), &mut memory);
        }
        let samples = strike(48_000.0, |input| tube.next(input, &mut memory));
        let cents = cents_off(&samples, 700.0, 48_000.0);
        assert!(cents.abs() <= 3.0, "{cents}");
    }

    #[test]
    fn an_offset_does_not_stay() {
        for frequency_hz in [100.0, 10_000.0] {
            let mut tube = TubeResonator::new(48_000.0);
            tube.set(&settings(frequency_hz), 0);
            let mut memory = memory(48_000.0);
            let held = Excitation::tonal(1.0, HELD);
            let samples: Vec<f32> = (0..96_000).map(|_| tube.next(held, &mut memory)).collect();
            let mean = samples[95_040..].iter().sum::<f32>() / 960.0;
            assert!(mean.abs() < 0.001, "{frequency_hz} Hz: {mean}");
        }
    }

    #[test]
    fn a_cleared_tube_ignores_what_its_memory_holds() {
        let mut tube = TubeResonator::new(48_000.0);
        tube.set(&settings(110.0), 0);
        let mut memory = memory(48_000.0);
        memory.fill(1.0);
        strike(48_000.0, |input| tube.next(input, &mut memory));
        tube.clear();
        for _ in 0..memory.len() {
            assert_eq!(tube.next(Excitation::default(), &mut memory), 0.0);
        }
    }

    #[test]
    fn short_memory_never_panics() {
        for length in 0..16 {
            let mut tube = TubeResonator::new(48_000.0);
            tube.set(&settings(20.0), 0);
            let mut memory = vec![0.0; length];
            let samples = strike(48_000.0, |input| tube.next(input, &mut memory));
            assert!(samples.iter().all(|sample| sample.is_finite()));
        }
    }

    /// Three seconds of a tube that speaks, and the peak two rings after the breath.
    fn blow(settings: &TubeSettings, sample_rate: f32) -> (Vec<f32>, f32) {
        let mut tube = TubeResonator::new(sample_rate);
        tube.set(settings, 0);
        let mut memory = memory(sample_rate);
        let mut random = Random(3);
        let mut play = |seconds: f32, breath: f32| -> Vec<f32> {
            (0..(seconds * sample_rate) as usize)
                .map(|_| {
                    let noise = Excitation::noise(2.0 * random.next() - 1.0, HELD.scaled(breath));
                    tube.next(noise, &mut memory)
                })
                .collect()
        };
        play(1.0, 0.5);
        let blown = play(3.0, 0.5);
        play(2.0 * settings.ring_seconds, 0.0);
        (blown, peak(&play(0.2, 0.0)))
    }

    fn struck(settings: &TubeSettings, sample_rate: f32) -> Vec<f32> {
        let mut tube = TubeResonator::new(sample_rate);
        tube.set(settings, 0);
        let mut memory = memory(sample_rate);
        strike(sample_rate, |input| tube.next(input, &mut memory))
    }

    fn memory(sample_rate: f32) -> Vec<f32> {
        vec![0.0; TubeResonator::memory_len(sample_rate, LOWEST_HZ)]
    }

    fn settings(frequency_hz: f32) -> TubeSettings {
        TubeSettings {
            frequency_hz,
            flare: 1.0,
            cutoff_hz: 32.0 * frequency_hz,
            ring_seconds: 5.0,
            driven_ring_seconds: 5.0,
            burst_seconds: 0.001,
            reed: 0.0,
            air: 1.0,
            stiffness: 0.0,
        }
    }

    /// That of one partial at 48 kHz.
    fn amplitude(samples: &[f32], hertz: f32) -> f64 {
        let step = core::f64::consts::TAU * f64::from(hertz) / 48_000.0;
        let window = core::f64::consts::TAU / samples.len() as f64;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            let index = index as f64;
            let level = f64::from(*sample) * (0.5 - 0.5 * libm::cos(window * index));
            real += level * libm::cos(step * index);
            imaginary += level * libm::sin(step * index);
        }
        libm::hypot(real, imaginary) / samples.len() as f64
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |peak, x| f32::max(peak, x.abs()))
    }

    /// Numbers from 0 to 1, the same in every run.
    struct Random(u32);

    impl Random {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1 << 24) as f32
        }
    }
}
