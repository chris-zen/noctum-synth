//! Waveguide string: a delay line one period long, with a damping lowpass and
//! allpasses for stiffness in its loop (Karplus-Strong, extended).

use synth_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        effects::{DelayLine, DelayLineState},
        exciter::Excitation,
        linear_ramp::LinearRamp,
        resonator::{ring_factor, rotation},
        soft_limit,
    },
    math::{F32, TAU},
};

const STAGES: usize = 4;
/// Samples the interpolation reads beyond the delay, and one to spare.
const READ_MARGIN: usize = 4;
const MIN_DELAY_SAMPLES: f32 = 2.0;
/// The allpasses hold a wave back by at most a period over this: half of it in
/// all.
const STIFF_PERIOD_SHARE: f32 = 2.0 * STAGES as f32;
/// Shorter periods have little room for stiffness. One allpass then sets the
/// fraction of the delay, since interpolation would soon damp such high notes.
const SHORT_PERIOD_SAMPLES: f32 = 12.0;
/// Highest note, as a share of the sample rate: three samples per period.
const MAX_FREQUENCY: f32 = 0.33;
const INPUT_GAIN: f32 = 0.7;
/// A larger change of the delay, as a ratio, fades from one length to the other
/// instead of gliding, which would sweep the wave through all in between.
const MAX_GLIDE: f32 = 0.03;
const LENGTH_FADE_SECONDS: f32 = 0.004;
/// The interpolation delays waves of a shorter period, in samples, by an amount
/// worth correcting.
const CORRECTED_PERIOD: f32 = 64.0;
/// The most that a constant offset in the loop may outlast the note: the
/// lowpass does not damp it, unlike every partial.
const MAX_OFFSET_RING: f32 = 2.0;
/// Keeps the loop stable however long the ring.
const MAX_FEEDBACK: f32 = 0.999_95;
/// A burst much shorter than a period is not made up for beyond this.
const MAX_BURST_GAIN: f32 = 2.5;
/// Loss per period below which a held input is not turned down further.
const MIN_LOSS: f32 = 0.001;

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
    pub fn memory_len(sample_rate: f32, lowest_hz: f32) -> usize {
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
        let half_sin = F32(0.5 * angle).accurate_sin_cos().0.as_f32();
        let lowpass_coefficient = -libm::expm1f(-TAU * settings.cutoff_hz / self.sample_rate);
        // Its response at the fundamental, with `turn` for `1 - cos`: without a
        // difference of nearly equal numbers when the corner is low.
        let pole = 1.0 - lowpass_coefficient;
        let turn = 2.0 * half_sin * half_sin;
        let lowpass_gain = lowpass_coefficient
            / F32(lowpass_coefficient * lowpass_coefficient + 2.0 * pole * turn)
                .sqrt()
                .as_f32();
        let lowpass_delay = libm::atan2f(pole * sin, lowpass_coefficient + pole * turn) / angle;

        let around = period - lowpass_delay;
        let (stages, stiffness, delay) = if !is_short {
            let longest = period / STIFF_PERIOD_SHARE;
            let held_back = (settings.dispersion_seconds * self.sample_rate)
                .min(longest)
                .max(1.0);
            let c = -(held_back - 1.0) / (held_back + 1.0);
            // At the fundamental, a little less than at 0 Hz.
            let allpass_delay = 1.0 - 2.0 * libm::atan2f(c * sin, 1.0 + c * cos) / angle;
            let delay = around - STAGES as f32 * allpass_delay;
            let delay = if period < CORRECTED_PERIOD {
                hermite_setting(delay, angle)
            } else {
                delay
            };
            (STAGES, c, delay)
        } else {
            let delay = (around - 0.5) as u32 as f32;
            let fraction = around - delay;
            let sine = |turn: f32| F32(0.5 * turn * angle).accurate_sin_cos().0.as_f32();
            (1, sine(1.0 - fraction) / sine(1.0 + fraction), delay)
        };
        let delay = delay.max(MIN_DELAY_SAMPLES);
        if self.stages != stages {
            self.stages = stages;
            self.allpasses = [0.0; STAGES];
        }

        // Make up the loss of the lowpass at the fundamental, so it rings as asked.
        let feedback_for = |ring_seconds: f32| {
            let per_period = ring_factor(1.0 / frequency, ring_seconds);
            (per_period / lowpass_gain)
                .min(ring_factor(1.0 / frequency, MAX_OFFSET_RING * ring_seconds))
                .min(MAX_FEEDBACK)
        };
        let feedback = feedback_for(settings.ring_seconds);

        let position = settings.strike_position.clamp(0.0, 0.5);
        let echo_delay = (position * period).max(MIN_DELAY_SAMPLES);
        // The echo leaves this of the note itself, and of all partials together
        // the root of two; the level is right between them.
        let note_level = 2.0 * F32(0.5 * echo_delay * angle).sin().as_f32();
        let echo_level = 1.0 / F32(core::f32::consts::SQRT_2 * note_level).sqrt().as_f32();
        self.echo_level.set_target(echo_level, ramp_samples);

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
        } else {
            self.delay.set_target(delay, ramp_samples);
            self.echo_delay.set_target(echo_delay, ramp_samples);
        }
        self.lowpass_coefficient
            .set_target(lowpass_coefficient, ramp_samples);
        self.stiffness.set_target(stiffness, ramp_samples);
        self.feedback.set_target(feedback, ramp_samples);

        // What a wave of this level settles at, or peaks at for a burst, is about
        // the same for all four: noise adds up by power and a held input until it
        // makes up for the loss.
        let loss = (1.0 - feedback_for(settings.driven_ring_seconds)).max(MIN_LOSS);
        let burst_loss = loss + 1.0 / (settings.burst_seconds * frequency);
        let gains = InputGains {
            tonal_burst: burst_loss.min(MAX_BURST_GAIN),
            tonal_held: loss,
            noise_burst: F32((2.0 * burst_loss).min(MAX_BURST_GAIN)).sqrt().as_f32(),
            noise_held: F32(loss).sqrt().as_f32(),
        };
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
    #[audio_rate]
    pub fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        let feedback = self.feedback.next();
        let gains = self.gains.next();
        let Excitation { tonal, noise } = excitation;
        let input = INPUT_GAIN
            * (gains.tonal_burst * tonal.burst
                + gains.tonal_held * tonal.held
                + gains.noise_burst * noise.burst
                + gains.noise_held * noise.held);

        let Some(mut line) = DelayLine::new(memory, &mut self.line) else {
            return soft_limit(input);
        };
        let mut wave = line.read_hermite(self.delay.next());
        let mut echo = line.read(self.echo_delay.next());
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
        self.echo_level.next() * (sample - echo)
    }
}

/// How much of each part of the excitation enters the string.
#[derive(Default)]
struct InputGains<T> {
    tonal_burst: T,
    tonal_held: T,
    noise_burst: T,
    noise_held: T,
}

impl InputGains<LinearRamp> {
    fn set_target(&mut self, gains: &InputGains<f32>, samples: u32) {
        self.tonal_burst.set_target(gains.tonal_burst, samples);
        self.tonal_held.set_target(gains.tonal_held, samples);
        self.noise_burst.set_target(gains.noise_burst, samples);
        self.noise_held.set_target(gains.noise_held, samples);
    }

    #[inline]
    fn next(&mut self) -> InputGains<f32> {
        InputGains {
            tonal_burst: self.tonal_burst.next(),
            tonal_held: self.tonal_held.next(),
            noise_burst: self.noise_burst.next(),
            noise_held: self.noise_held.next(),
        }
    }
}

/// The delay to ask of [`DelayLine::read_hermite`] so that a wave that turns by
/// `angle` per sample is held back by `delay` samples.
fn hermite_setting(delay: f32, angle: f32) -> f32 {
    let (sin, cos) = F32(angle).accurate_sin_cos();
    let (sin, cos) = (sin.as_f32(), cos.as_f32());
    let (sin2, cos2) = (2.0 * sin * cos, 2.0 * cos * cos - 1.0);
    let actual = |setting: f32| {
        let whole = setting as u32 as f32;
        let t = setting - whole;
        let (t2, t3) = (t * t, t * t * t);
        // Weights of the four samples, the first one ahead of `whole`.
        let w0 = -0.5 * t + t2 - 0.5 * t3;
        let w1 = 1.0 - 2.5 * t2 + 1.5 * t3;
        let w2 = 0.5 * t + 2.0 * t2 - 1.5 * t3;
        let w3 = 0.5 * (t3 - t2);
        let real = (w0 + w2) * cos + w1 + w3 * cos2;
        let lag = (w2 - w0) * sin + w3 * sin2;
        whole + libm::atan2f(lag, real) / angle
    };
    // It grows with the setting, steeply in places, so halve the range.
    let (mut low, mut high) = (delay - 0.5, delay + 0.5);
    for _ in 0..12 {
        let middle = 0.5 * (low + high);
        if actual(middle) < delay {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use crate::dsp::{
        exciter::Drive,
        resonator::testing::{SAMPLE_RATES, cents_off, strike},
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
        }
    }
}
