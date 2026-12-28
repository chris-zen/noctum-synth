//! Waveguide string: a delay line one period long, with a damping lowpass and
//! allpasses for stiffness in its loop (Karplus-Strong, extended).

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        effects::{DelayLine, DelayLineState},
        exciter::Excitation,
        linear_ramp::LinearRamp,
        resonator::{
            feedback_loop::{
                InputGains, LENGTH_FADE_SECONDS, LoopLowpass, MAX_FREQUENCY, MAX_GLIDE,
                MIN_DELAY_SAMPLES, READ_MARGIN, SHORT_PERIOD_SAMPLES, delay_with_allpass,
                interpolated_delay, loop_feedback,
            },
            rotation,
        },
        soft_limit,
    },
    math::F32,
};

const STAGES: usize = 4;
/// The allpasses hold a wave back by at most a period over this: half of it in
/// all.
const STIFF_PERIOD_SHARE: f32 = 2.0 * STAGES as f32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveguideStringSettings {
    pub frequency_hz: f32,
    /// Corner of the lowpass that the wave meets once per period; none if it is
    /// far above the audible range.
    pub cutoff_hz: f32,
    /// How far each of the four stiffness allpasses holds back low frequencies,
    /// which stretches the partials. One sample or less is a flexible string;
    /// all four take half a period at most.
    pub dispersion_seconds: f32,
    /// Seconds for the fundamental to fall by 60 dB. Less with a cutoff close to
    /// the note, whose loss the loop cannot make up in full.
    pub ring_seconds: f32,
    /// The ring whose loss the excitation makes up for: that of the held note,
    /// also once a damper shortens `ring_seconds`. A damper then takes sound
    /// away instead of making the string take in more.
    pub driven_ring_seconds: f32,
    /// Time constant of the bursts that drive the string. A longer one adds up
    /// over more periods, which the string makes up for.
    pub burst_seconds: f32,
    /// Where the string is plucked or bowed, along its length from 0 to 0.5. The
    /// partials that do not move there are missing.
    pub strike_position: f32,
    /// How much of a pickup is heard in place of the bridge, from 0 to 1. The
    /// bridge has every partial; a pickup lacks those that do not move at it.
    pub pickup: f32,
    /// Where the pickup is, as `strike_position`.
    pub pickup_position: f32,
}

pub struct WaveguideString {
    sample_rate: f32,
    settings: Option<WaveguideStringSettings>,
    line: DelayLineState,
    delay: LinearRamp,
    /// The delay before a change of length, and how much of it is still heard.
    old_delay: f32,
    old_share: f32,
    /// What the wave takes from the strike to the near end and back.
    echo_delay: LinearRamp,
    old_echo_delay: f32,
    echo_level: LinearRamp,
    pickup: Pickup,
    lowpass: f32,
    lowpass_coefficient: LinearRamp,
    stiffness: LinearRamp,
    allpasses: [f32; STAGES],
    /// How many of the allpasses are in the loop.
    stages: usize,
    feedback: LinearRamp,
    gains: InputGains<LinearRamp>,
}

impl WaveguideString {
    /// A silent string that needs [`Self::set`] before it plays.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            settings: None,
            line: DelayLineState::default(),
            delay: LinearRamp::new(MIN_DELAY_SAMPLES),
            old_delay: MIN_DELAY_SAMPLES,
            old_share: 0.0,
            echo_delay: LinearRamp::new(MIN_DELAY_SAMPLES),
            old_echo_delay: MIN_DELAY_SAMPLES,
            echo_level: LinearRamp::new(1.0),
            pickup: Pickup::new(),
            lowpass: 0.0,
            lowpass_coefficient: LinearRamp::new(1.0),
            stiffness: LinearRamp::new(0.0),
            allpasses: [0.0; STAGES],
            stages: STAGES,
            feedback: LinearRamp::new(0.0),
            gains: InputGains::default(),
        }
    }

    /// Delay memory, in samples, for notes down to `lowest_hz`. With less, low
    /// notes play sharp.
    pub const fn memory_len(sample_rate: f32, lowest_hz: f32) -> usize {
        (sample_rate / lowest_hz) as usize + READ_MARGIN
    }

    /// Applies new settings over the next `ramp_samples`; 0 jumps to them, as a
    /// string struck at a new pitch does. The first settings always jump.
    #[control_rate]
    pub fn set(&mut self, settings: &WaveguideStringSettings, ramp_samples: u32) {
        if self.settings == Some(*settings) && ramp_samples > 0 {
            return;
        }
        let ramp_samples = self.settings.map_or(0, |_| ramp_samples);
        self.settings = Some(*settings);
        let frequency = settings
            .frequency_hz
            .clamp(1.0, MAX_FREQUENCY * self.sample_rate);
        let period = self.sample_rate / frequency;
        let (sin, cos, angle) = rotation(frequency, self.sample_rate);

        let is_short = period < SHORT_PERIOD_SAMPLES;
        let lowpass = LoopLowpass::new(settings.cutoff_hz, self.sample_rate, sin, angle);
        let around = period - lowpass.delay;
        let (stages, stiffness, delay) = if !is_short {
            let longest = period / STIFF_PERIOD_SHARE;
            let held_back = (settings.dispersion_seconds * self.sample_rate)
                .min(longest)
                .max(1.0);
            let c = -(held_back - 1.0) / (held_back + 1.0);
            // At the fundamental, a little less than at 0 Hz.
            let allpass_delay = 1.0 - 2.0 * libm::atan2f(c * sin, 1.0 + c * cos) / angle;
            let delay = around - STAGES as f32 * allpass_delay;
            (STAGES, c, interpolated_delay(delay, period, angle))
        } else {
            let (delay, c) = delay_with_allpass(around, angle);
            (1, c, delay)
        };
        let delay = delay.max(MIN_DELAY_SAMPLES);
        if self.stages != stages {
            self.stages = stages;
            self.allpasses = [0.0; STAGES];
        }

        let feedback_for =
            |ring_seconds| loop_feedback(1.0 / frequency, ring_seconds, lowpass.gain);
        let feedback = feedback_for(settings.ring_seconds);

        let position = settings.strike_position.clamp(0.0, 0.5);
        let echo_delay = (position * period).max(MIN_DELAY_SAMPLES);
        // The echo leaves this of the note itself, and of all partials together
        // the root of two; the level is right between them.
        let note_level = 2.0 * F32(0.5 * echo_delay * angle).sin().as_f32();
        let echo_level = 1.0 / F32(core::f32::consts::SQRT_2 * note_level).sqrt().as_f32();
        self.echo_level.set_target(echo_level, ramp_samples);
        let has_pickup = settings.pickup > 0.0 || self.pickup.is_heard();
        if has_pickup {
            self.pickup.set(settings, period, angle, ramp_samples);
        }

        let current = self.delay.value();
        if ramp_samples == 0 {
            self.old_share = 0.0;
            self.delay.set_target(delay, 0);
            self.echo_delay.set_target(echo_delay, 0);
        } else if self.old_share == 0.0 && (delay - current).abs() > MAX_GLIDE * current {
            self.old_share = 1.0;
            self.old_delay = current;
            self.delay.set_target(delay, 0);
            self.old_echo_delay = self.echo_delay.value();
            self.echo_delay.set_target(echo_delay, 0);
            self.pickup.jump();
        } else {
            self.delay.set_target(delay, ramp_samples);
            self.echo_delay.set_target(echo_delay, ramp_samples);
        }
        self.lowpass_coefficient
            .set_target(lowpass.coefficient, ramp_samples);
        self.stiffness.set_target(stiffness, ramp_samples);
        self.feedback.set_target(feedback, ramp_samples);

        let gains = InputGains::new(
            1.0 - feedback_for(settings.driven_ring_seconds),
            settings.burst_seconds * frequency,
        );
        self.gains.set_target(&gains, ramp_samples);
    }

    /// Silences the string. Its memory need not be cleared, and may have been
    /// used by something else in between.
    pub fn clear(&mut self) {
        self.line.clear();
        self.lowpass = 0.0;
        self.allpasses = [0.0; STAGES];
    }

    /// Renders one sample. `memory` must be the same on every call until
    /// [`Self::clear`]; without enough of it the input passes unchanged.
    // Out of line, or a caller that cannot be marked for fast memory, as a
    // closure, takes it along to slow memory.
    #[inline(never)]
    #[audio_rate]
    pub fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        let feedback = self.feedback.next();
        let input = self.gains.next().of(excitation);

        let Some(mut line) = DelayLine::new(memory, &mut self.line) else {
            return soft_limit(input);
        };
        let mut wave = line.read_hermite(self.delay.next());
        let echo_delay = self.echo_delay.next();
        let mut echo = line.read(echo_delay);
        let missing = if self.pickup.is_heard() {
            let old = (self.old_share, self.old_echo_delay);
            self.pickup.missing(&line, echo_delay, old)
        } else {
            0.0
        };
        if self.old_share > 0.0 {
            echo += self.old_share * (line.read(self.old_echo_delay) - echo);
            let old = line.read_hermite(self.old_delay);
            wave += self.old_share * (old - wave);
            self.old_share =
                (self.old_share - 1.0 / (LENGTH_FADE_SECONDS * self.sample_rate)).max(0.0);
        }
        self.lowpass += self.lowpass_coefficient.next() * (wave - self.lowpass);
        wave = self.lowpass;
        let stiffness = self.stiffness.next();
        for state in &mut self.allpasses[..self.stages] {
            let output = stiffness * wave + *state;
            *state = wave - stiffness * output;
            wave = output;
        }
        let sample = soft_limit(input + feedback * wave);
        line.write(sample);
        // Heard at the strike instead of struck there, which is the same: the
        // string is linear until it is driven hard.
        let bridge = self.echo_level.next() * (sample - echo);
        if self.pickup.is_heard() {
            self.pickup.heard(bridge, self.echo_level.value() * missing)
        } else {
            bridge
        }
    }
}

/// What is heard at a place along the string: the wave at the bridge less the one
/// that has been to the place and back, which comes later.
struct Pickup {
    share: LinearRamp,
    level: LinearRamp,
    delay: LinearRamp,
    /// The delay before a change of length.
    old_delay: f32,
}

impl Pickup {
    fn new() -> Self {
        Self {
            share: LinearRamp::new(0.0),
            level: LinearRamp::new(1.0),
            delay: LinearRamp::new(MIN_DELAY_SAMPLES),
            old_delay: MIN_DELAY_SAMPLES,
        }
    }

    #[inline(always)]
    fn is_heard(&self) -> bool {
        self.share.value() > 0.0 || self.share.is_moving()
    }

    #[inline(never)]
    #[control_rate]
    fn set(
        &mut self,
        settings: &WaveguideStringSettings,
        period: f32,
        angle: f32,
        ramp_samples: u32,
    ) {
        let position = settings.pickup_position.clamp(0.0, 0.5);
        let delay = (position * period).max(MIN_DELAY_SAMPLES);
        let share = settings.pickup.clamp(0.0, 1.0);
        // As with the strike: between the level of the note and that of all
        // partials together.
        let half = F32(0.5 * delay * angle).sin().as_f32();
        let left = 1.0 - share;
        let note = left * left + 4.0 * share * half * half;
        let all = 1.0 + share * share;
        let level = 1.0
            / F32(F32((note * all).max(1e-4)).sqrt().as_f32())
                .sqrt()
                .as_f32();
        // It sets out from where it is to be.
        let delay_samples = if self.is_heard() { ramp_samples } else { 0 };
        self.delay.set_target(delay, delay_samples);
        self.share.set_target(share, ramp_samples);
        self.level.set_target(level, ramp_samples);
    }

    /// The string changes its length at once.
    fn jump(&mut self) {
        if self.is_heard() {
            self.old_delay = self.delay.value();
        }
    }

    /// What the place takes away, before its level: the wave that comes from there,
    /// less its own echo of the strike. `old` is the share of the length before and
    /// the delay of that echo then.
    #[inline(never)]
    #[audio_rate]
    fn missing(
        &mut self,
        line: &DelayLine<'_>,
        echo_delay: f32,
        (old_share, old_echo_delay): (f32, f32),
    ) -> f32 {
        let between =
            |delay: f32, echo_delay: f32| line.read(delay) - line.read(delay + echo_delay);
        let mut missing = between(self.delay.next(), echo_delay);
        if old_share > 0.0 {
            missing += old_share * (between(self.old_delay, old_echo_delay) - missing);
        }
        missing
    }

    #[inline(always)]
    fn heard(&mut self, bridge: f32, missing: f32) -> f32 {
        self.level.next() * (bridge - self.share.next() * missing)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use crate::{
        dsp::{
            exciter::Drive,
            resonator::testing::{SAMPLE_RATES, cents_off, strike},
        },
        math::TAU,
    };

    use super::*;

    const LOWEST_HZ: f32 = 20.0;

    #[test]
    fn it_is_in_tune_stiff_or_not_at_every_sample_rate() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [27.5, 110.0, 440.0, 1_760.0, 4_186.0, 8_372.0, 11_175.0] {
                for dispersion_seconds in [0.0, 0.0004] {
                    let settings = WaveguideStringSettings {
                        dispersion_seconds,
                        ..settings(frequency_hz)
                    };
                    let mut string = WaveguideString::new(sample_rate);
                    string.set(&settings, 0);
                    let mut memory = vec![0.0; WaveguideString::memory_len(sample_rate, LOWEST_HZ)];
                    let samples = strike(sample_rate, |input| string.next(input, &mut memory));
                    let cents = cents_off(&samples, frequency_hz, sample_rate);
                    assert!(
                        cents.abs() <= 3.0,
                        "{sample_rate} {frequency_hz} Hz {dispersion_seconds}: {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn a_change_of_pitch_does_not_click() {
        for (from, to) in [
            (110.0, 165.0),
            (165.0, 110.0),
            (110.0, 111.0),
            (4_000.0, 7_500.0),
        ] {
            let sample_rate = 48_000.0;
            let mut string = WaveguideString::new(sample_rate);
            let dull = |frequency_hz| WaveguideStringSettings {
                cutoff_hz: 2.0 * frequency_hz,
                ring_seconds: 20.0,
                driven_ring_seconds: 20.0,
                ..settings(frequency_hz)
            };
            string.set(&dull(from), 0);
            let mut memory = vec![0.0; WaveguideString::memory_len(sample_rate, LOWEST_HZ)];
            // A held sine, so that the string sounds smoothly.
            let mut samples = vec![];
            for index in 0..48_000 {
                if index == 40_000 {
                    string.set(&dull(to), 32);
                }
                let sine = F32(TAU * from * index as f32 / sample_rate).sin().as_f32();
                let drive = Drive {
                    burst: 0.0,
                    held: 0.5,
                };
                samples.push(string.next(Excitation::tonal(sine, drive), &mut memory));
            }
            let step = |range: core::ops::Range<usize>| {
                samples[range]
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).abs())
                    .fold(0.0_f32, f32::max)
            };
            let (before, change) = (step(30_000..40_000), step(39_999..41_000));
            assert!(change < 2.5 * before, "{from} to {to}: {change}, {before}");
        }
    }

    #[test]
    fn an_offset_falls_with_the_note() {
        let mut string = WaveguideString::new(48_000.0);
        string.set(
            &WaveguideStringSettings {
                cutoff_hz: 2_000.0,
                ring_seconds: 0.4,
                ..settings(1_000.0)
            },
            0,
        );
        let mut memory = vec![0.0; WaveguideString::memory_len(48_000.0, LOWEST_HZ)];
        // In the loop: the echo of the strike takes it out of what is heard.
        let samples = strike(48_000.0, |input| {
            string.next(input, &mut memory);
            string.lowpass
        });
        let offset = |from: usize| samples[from..from + 48].iter().sum::<f32>();
        let decibels = 20.0 * libm::log10f(offset(38_448) / offset(48));
        assert!((decibels + 60.0).abs() < 3.0, "{decibels} dB in 0.8 s");
    }

    #[test]
    fn a_cleared_string_ignores_what_its_memory_holds() {
        let sample_rate = 48_000.0;
        let mut string = WaveguideString::new(sample_rate);
        string.set(&settings(110.0), 0);
        let mut memory = vec![1.0; WaveguideString::memory_len(sample_rate, LOWEST_HZ)];
        strike(sample_rate, |input| string.next(input, &mut memory));
        string.clear();
        for _ in 0..memory.len() {
            assert_eq!(string.next(Excitation::default(), &mut memory), 0.0);
        }
    }

    #[test]
    fn short_memory_never_panics() {
        for length in 0..8 {
            let mut string = WaveguideString::new(48_000.0);
            string.set(&settings(20.0), 0);
            let mut memory = vec![0.0; length];
            let samples = strike(48_000.0, |input| string.next(input, &mut memory));
            assert!(samples.iter().all(|sample| sample.is_finite()));
        }
    }

    fn settings(frequency_hz: f32) -> WaveguideStringSettings {
        WaveguideStringSettings {
            frequency_hz,
            cutoff_hz: 32.0 * frequency_hz,
            dispersion_seconds: 0.0,
            ring_seconds: 5.0,
            driven_ring_seconds: 5.0,
            burst_seconds: 0.001,
            strike_position: 0.25,
            pickup: 0.0,
            pickup_position: 0.25,
        }
    }

    /// The partials that do not move at the pickup are gone; the note stays, about
    /// as loud and in tune.
    #[test]
    fn a_pickup_lacks_the_partials_that_do_not_move_there() {
        let play = |frequency_hz, pickup, pickup_position| {
            let mut string = WaveguideString::new(48_000.0);
            let settings = WaveguideStringSettings {
                strike_position: 0.13,
                pickup,
                pickup_position,
                ..settings(frequency_hz)
            };
            string.set(&settings, 0);
            let mut memory = vec![0.0; WaveguideString::memory_len(48_000.0, LOWEST_HZ)];
            strike(48_000.0, |input| string.next(input, &mut memory))
        };
        let level = |samples: &[f32], hertz: f32| {
            let step = f64::from(TAU * hertz / 48_000.0);
            let (mut real, mut imaginary) = (0.0, 0.0);
            for (index, sample) in samples[..24_000].iter().enumerate() {
                real += f64::from(*sample) * libm::cos(step * index as f64);
                imaginary += f64::from(*sample) * libm::sin(step * index as f64);
            }
            libm::hypot(real, imaginary)
        };
        let bridge = play(110.0, 0.0, 0.25);
        for (position, missing, present) in [(0.5, 2.0, 3.0), (0.25, 4.0, 3.0)] {
            let heard = play(110.0, 1.0, position);
            let over = |n: f32| level(&heard, 110.0 * n) / level(&bridge, 110.0 * n);
            assert!(over(missing) < 0.1 * over(present), "{position}");
            assert!((0.6..1.7).contains(&over(1.0)), "{position}: {}", over(1.0));
        }
        for frequency_hz in [41.2, 440.0, 4_186.0] {
            let cents = cents_off(&play(frequency_hz, 1.0, 0.1), frequency_hz, 48_000.0);
            assert!(cents.abs() <= 3.0, "{frequency_hz} Hz: {cents} cents");
        }
    }
}
