//! Modal resonator: a bank of decaying sine resonators, one per mode of the object.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        exciter::{Excitation, REFERENCE_SAMPLE_RATE},
        resonator::{ring_factor, rotation},
    },
    math::{F32, PI, PowerBase, TAU},
};

/// Enough for the partials of a low string to reach 1.3 kHz.
const MODES: usize = 40;
/// Seconds in which a mode that leaves the audible range falls by 60 dB.
const LEAVING_RING_SECONDS: f32 = 0.01;
const OUTPUT_GAIN: f32 = 0.5;
/// A periodic wave has less in each of its partials than noise has around a mode.
const TONAL_GAIN: f32 = 2.0;
/// Even a mode struck where it does not move sounds a little.
const MIN_STRIKE: f32 = 0.15;

/// An object whose modes the bank can have, in the order that
/// [`ModalSettings::object`] moves through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalObject {
    String,
    /// A bar with free ends.
    Bar,
    /// A round drum skin.
    Membrane,
    /// A square plate.
    Plate,
}

impl ModalObject {
    pub const ALL: [Self; 4] = [Self::String, Self::Bar, Self::Membrane, Self::Plate];

    /// Frequencies of the modes over that of the first.
    const fn ratios(self) -> &'static [f32; MODES] {
        match self {
            Self::String => &[
                1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0,
                16.0, 17.0, 18.0, 19.0, 20.0, 21.0, 22.0, 23.0, 24.0, 25.0, 26.0, 27.0, 28.0, 29.0,
                30.0, 31.0, 32.0, 33.0, 34.0, 35.0, 36.0, 37.0, 38.0, 39.0, 40.0,
            ],
            Self::Bar => &[
                1.0, 2.757, 5.404, 8.933, 13.34, 18.64, 24.81, 31.87, 39.81, 48.63, 58.34, 68.93,
                80.4, 92.75, 106.0, 120.1, 135.1, 151.0, 167.7, 185.4, 203.9, 223.3, 243.6, 264.8,
                286.8, 309.8, 333.6, 358.3, 383.9, 410.4, 437.7, 465.9, 495.1, 525.1, 555.9, 587.7,
                620.3, 653.9, 688.3, 723.6,
            ],
            // Zeros of the Bessel functions.
            Self::Membrane => &[
                1.0, 1.593, 2.136, 2.295, 2.653, 2.917, 3.155, 3.5, 3.598, 3.647, 4.059, 4.132,
                4.23, 4.601, 4.61, 4.832, 4.903, 5.084, 5.131, 5.412, 5.54, 5.553, 5.651, 5.977,
                6.019, 6.153, 6.163, 6.209, 6.483, 6.529, 6.669, 6.746, 6.849, 6.944, 7.071, 7.169,
                7.325, 7.402, 7.468, 7.515,
            ],
            Self::Plate => &[
                1.0, 2.5, 4.0, 5.0, 6.5, 8.5, 9.0, 10.0, 12.5, 13.0, 14.5, 16.0, 17.0, 18.5, 20.0,
                20.5, 22.5, 25.0, 26.0, 26.5, 29.0, 30.5, 32.5, 34.0, 36.0, 36.5, 37.0, 40.0, 41.0,
                42.5, 44.5, 45.0, 48.5, 49.0, 50.0, 50.5, 52.0, 53.0, 54.5, 56.5,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModalSettings {
    /// Frequency of the first mode.
    pub frequency_hz: f32,
    /// Position in [`ModalObject::ALL`]; between two objects the modes glide
    /// from those of one to those of the other.
    pub object: f32,
    /// Seconds for the first mode to fall by 60 dB.
    pub ring_seconds: f32,
    /// The ring whose loss the excitation makes up for: that of the held note,
    /// also once a damper shortens `ring_seconds`. A damper then takes sound
    /// away instead of making the modes take in more.
    pub driven_ring_seconds: f32,
    /// How much sooner higher modes die: a mode of ratio `r` rings
    /// `r^damping_slope` times shorter.
    pub damping_slope: f32,
    /// How much quieter higher modes start: by `r^gain_slope`.
    pub gain_slope: f32,
    /// Where the object is struck, along its length from 0 to 1.
    pub strike_position: f32,
    /// How much of a pickup at `pickup_position` is heard in place of the whole
    /// object, from 0 to 1. As a new strike position, it is for what comes in
    /// from then on: the modes that ring keep their levels.
    pub pickup: f32,
    pub pickup_position: f32,
    /// Time constant of the bursts that drive the modes. A longer one adds up
    /// for longer, which the bank makes up for.
    pub burst_seconds: f32,
}

pub struct ModalResonator {
    sample_rate: f32,
    settings: Option<ModalSettings>,
    /// Samples until the input gains reach those of the settings.
    ramp_remaining: u32,
    /// The settings that the modes' [`Shape`]s are for.
    shaped_for: Option<ShapeSettings>,
    shapes: [Shape; MODES],
    modes: [Mode; MODES],
}

impl ModalResonator {
    /// A silent bank that needs [`Self::set`] before it plays.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            settings: None,
            ramp_remaining: 0,
            shaped_for: None,
            shapes: [Shape::default(); MODES],
            modes: [Mode::default(); MODES],
        }
    }

    /// Applies new settings. They change how the modes turn and what they take
    /// in, not how loud they are, so a jump makes no step in the sound. What they
    /// take in moves over `ramp_samples`, except for the first settings.
    #[control_rate]
    pub fn set(&mut self, settings: &ModalSettings, ramp_samples: u32) {
        if self.settings == Some(*settings) {
            return;
        }
        let ramp_samples = self.settings.map_or(0, |_| ramp_samples);
        self.settings = Some(*settings);
        self.shape(settings);
        let rate = REFERENCE_SAMPLE_RATE / self.sample_rate;
        let burst_loss = 1.0 / (settings.burst_seconds * self.sample_rate);
        // Radians per sample between the modes of a string.
        let spacing = TAU * settings.frequency_hz / self.sample_rate;
        let (mut tonal_power, mut noise_power) = (0.0, 0.0);
        let mut heard = [1.0; MODES];
        if settings.pickup > 0.0 {
            listen_at(
                settings.pickup_position,
                settings.pickup.min(1.0),
                &mut heard,
            );
        }
        let highest = 0.45 * self.sample_rate;
        let is_damped = settings.driven_ring_seconds != settings.ring_seconds;

        let shapes = self.shapes.iter().zip(heard);
        for (mode, (shape, heard)) in self.modes.iter_mut().zip(shapes) {
            let Shape { ratio, base, swing } = *shape;
            let is_audible = settings.frequency_hz * ratio < highest;
            let frequency = (settings.frequency_hz * ratio).min(highest);
            let shortening = base.powf(settings.damping_slope);
            let mut ring = settings.ring_seconds / shortening;
            if !is_audible {
                // It takes nothing in, and a cut would click.
                ring = ring.min(LEAVING_RING_SECONDS);
            }
            let radius = ring_factor(1.0 / self.sample_rate, ring);
            let (sin, cos, _) = rotation(frequency, self.sample_rate);
            mode.cos = radius * cos;
            mode.sin = radius * sin;
            if !is_audible {
                mode.target = InputGains::default();
                continue;
            }

            let gain = heard * (MIN_STRIKE + swing) / base.powf(settings.gain_slope);
            let driven_radius = if is_damped {
                let driven_ring = settings.driven_ring_seconds / shortening;
                ring_factor(1.0 / self.sample_rate, driven_ring)
            } else {
                radius
            };
            let loss = 1.0 - driven_radius;
            noise_power += gain * gain;
            // The partials of a saw fall like this.
            tonal_power += (gain / ratio) * (gain / ratio);
            // What a mode settles at, or peaks at for a burst, is about the same
            // for all four: noise adds up by power and a held input until it makes
            // up for the loss.
            let burst_loss = loss + burst_loss;
            // Modes wider than the gaps between them answer a held input together.
            let overlap = PI * loss / spacing;
            let held_loss = loss / F32(1.0 + overlap * overlap).sqrt().as_f32();
            mode.target = InputGains {
                tonal_burst: gain * TONAL_GAIN * 2.0 * burst_loss,
                tonal_held: gain * TONAL_GAIN * 2.0 * held_loss,
                noise_burst: gain * F32(2.0 * burst_loss * rate).sqrt().as_f32(),
                noise_held: gain * F32(held_loss * rate).sqrt().as_f32(),
            };
        }
        // As loud with a few modes as with many.
        let [tonal, noise] =
            [tonal_power, noise_power].map(|power: f32| 1.0 / F32(power.max(1e-6)).sqrt().as_f32());
        let share = 1.0 / ramp_samples.max(1) as f32;
        for mode in &mut self.modes {
            let Mode { target, gains, .. } = mode;
            target.tonal_burst *= tonal;
            target.tonal_held *= tonal;
            target.noise_burst *= noise;
            target.noise_held *= noise;
            if ramp_samples == 0 {
                *gains = *target;
            }
            mode.gain_step = InputGains {
                tonal_burst: share * (target.tonal_burst - gains.tonal_burst),
                tonal_held: share * (target.tonal_held - gains.tonal_held),
                noise_burst: share * (target.noise_burst - gains.noise_burst),
                noise_held: share * (target.noise_held - gains.noise_held),
            };
        }
        self.ramp_remaining = ramp_samples;
    }

    /// Computes what of the modes stays the same while the object and the place
    /// of the strike do.
    #[control_rate]
    fn shape(&mut self, settings: &ModalSettings) {
        let ShapeSettings {
            object,
            strike_position,
        } = ShapeSettings::of(settings);
        let before = self.shaped_for.replace(ShapeSettings {
            object,
            strike_position,
        });
        if before.is_none_or(|before| before.object != object) {
            let last = ModalObject::ALL.len() - 1;
            let position = object.clamp(0.0, last as f32);
            let first = (position as usize).min(last - 1);
            let blend = position - first as f32;
            let lower = ModalObject::ALL[first].ratios();
            let upper = ModalObject::ALL[first + 1].ratios();
            for (shape, (lower, upper)) in self.shapes.iter_mut().zip(lower.iter().zip(upper)) {
                let ratio = lower * F32(upper / lower).powf(F32(blend)).as_f32();
                shape.ratio = ratio;
                shape.base = PowerBase::new(ratio);
            }
        }
        if before.is_none_or(|before| before.strike_position != strike_position) {
            for (index, shape) in self.shapes.iter_mut().enumerate() {
                shape.swing = F32(PI * strike_position * (index + 1) as f32)
                    .sin()
                    .as_f32()
                    .abs();
            }
        }
    }

    pub fn clear(&mut self) {
        for mode in &mut self.modes {
            mode.real = 0.0;
            mode.imaginary = 0.0;
        }
    }

    /// Renders one sample.
    pub fn next(&mut self, excitation: Excitation) -> f32 {
        let mut output = [0.0];
        self.render(&[excitation], &mut output);
        output[0]
    }

    /// Renders a sample for each of `excitation` into `output`, two modes at a time:
    /// what those are made of stays in registers, and one computes while the other
    /// waits for a result.
    // Out of line, or a caller that cannot be marked for fast memory, as a
    // closure, takes it along to slow memory.
    #[inline(never)]
    #[audio_rate]
    pub fn render(&mut self, excitation: &[Excitation], output: &mut [f32]) {
        let samples = excitation.len().min(output.len());
        let (excitation, output) = (&excitation[..samples], &mut output[..samples]);
        output.fill(0.0);
        // The last sample of a ramp has the gains of the settings as they are, and
        // so do those after it.
        let steps = (self.ramp_remaining.saturating_sub(1) as usize).min(samples);
        let (ramped, steady) = excitation.split_at(steps);
        let (ramped_output, steady_output) = output.split_at_mut(steps);
        let arrives = self.ramp_remaining > 0 && steps < samples;
        self.ramp_remaining = self.ramp_remaining.saturating_sub(samples as u32);
        const { assert!(MODES.is_multiple_of(2), "each mode is in a pair") };
        let (pairs, _) = self.modes.as_chunks_mut::<2>();
        for pair in pairs {
            let [mut first, mut second] = *pair;
            for (excitation, output) in ramped.iter().zip(ramped_output.iter_mut()) {
                first.gains.advance(&first.gain_step);
                second.gains.advance(&second.gain_step);
                *output = *output + first.next(excitation) + second.next(excitation);
            }
            if arrives {
                first.gains = first.target;
                second.gains = second.target;
            }
            for (excitation, output) in steady.iter().zip(steady_output.iter_mut()) {
                *output = *output + first.next(excitation) + second.next(excitation);
            }
            for (mode, now) in pair.iter_mut().zip([first, second]) {
                mode.gains = now.gains;
                mode.real = now.real;
                mode.imaginary = now.imaginary;
            }
        }
        for output in output {
            *output *= OUTPUT_GAIN;
        }
    }
}

/// The settings that a [`Shape`] depends on.
#[derive(Clone, Copy)]
struct ShapeSettings {
    object: f32,
    strike_position: f32,
}

impl ShapeSettings {
    const fn of(settings: &ModalSettings) -> Self {
        Self {
            object: settings.object,
            strike_position: settings.strike_position,
        }
    }
}

/// What a mode is by the object and the place of the strike alone.
#[derive(Clone, Copy, Default)]
struct Shape {
    /// Frequency over that of the first mode, and the same to take powers of.
    ratio: f32,
    base: PowerBase,
    /// How far the mode moves where the object is struck.
    swing: f32,
}

/// A point that turns at the mode's frequency and falls towards the centre.
#[derive(Clone, Copy, Default)]
struct Mode {
    /// Turn per sample, scaled by the loss.
    cos: f32,
    sin: f32,
    gains: InputGains,
    gain_step: InputGains,
    target: InputGains,
    real: f32,
    imaginary: f32,
}

impl Mode {
    #[inline(always)]
    fn next(&mut self, excitation: &Excitation) -> f32 {
        let input = self.gains.of(excitation);
        let real = self.cos * self.real - self.sin * self.imaginary + input;
        self.imaginary = self.sin * self.real + self.cos * self.imaginary;
        self.real = real;
        self.imaginary
    }
}

/// How much of each part of the excitation enters a mode.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct InputGains {
    tonal_burst: f32,
    tonal_held: f32,
    noise_burst: f32,
    noise_held: f32,
}

impl InputGains {
    #[inline(always)]
    fn advance(&mut self, step: &Self) {
        self.tonal_burst += step.tonal_burst;
        self.tonal_held += step.tonal_held;
        self.noise_burst += step.noise_burst;
        self.noise_held += step.noise_held;
    }

    #[inline(always)]
    fn of(&self, excitation: &Excitation) -> f32 {
        let Excitation { tonal, noise } = excitation;
        self.tonal_burst * tonal.burst
            + self.tonal_held * tonal.held
            + self.noise_burst * noise.burst
            + self.noise_held * noise.held
    }
}

/// How much of each mode a pickup at `position` hears, as far as it takes the
/// `share` of the whole object. A mode moves there by the sine of a multiple of the
/// same angle, which comes from the two before it: a sine per mode would be dear.
#[inline(never)]
#[control_rate]
fn listen_at(position: f32, share: f32, heard: &mut [f32; MODES]) {
    let (sin, cos) = F32(PI * position).accurate_sin_cos();
    let (mut swing, cosine) = (sin.as_f32(), cos.as_f32());
    let mut before = 0.0;
    for level in heard {
        *level = 1.0 + share * (MIN_STRIKE + swing.abs() - 1.0);
        (swing, before) = (2.0 * cosine * swing - before, swing);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::dsp::{
        exciter::Drive,
        resonator::testing::{SAMPLE_RATES, cents_off, strike},
    };

    use super::*;

    const SETTINGS: ModalSettings = ModalSettings {
        frequency_hz: 220.0,
        object: 0.0,
        ring_seconds: 4.0,
        driven_ring_seconds: 4.0,
        damping_slope: 0.6,
        gain_slope: 0.4,
        strike_position: 0.28,
        pickup: 0.0,
        pickup_position: 0.5,
        burst_seconds: 0.001,
    };

    #[test]
    fn the_first_mode_is_in_tune_for_every_object_and_sample_rate() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [55.0, 440.0, 4_186.0] {
                for object in [0.0, 1.0, 1.5, 3.0] {
                    let mut modal = ModalResonator::new(sample_rate);
                    modal.set(
                        &ModalSettings {
                            frequency_hz,
                            object,
                            ..SETTINGS
                        },
                        0,
                    );
                    let samples = strike(sample_rate, |input| modal.next(input));
                    let cents = cents_off(&samples, frequency_hz, sample_rate);
                    assert!(
                        cents.abs() <= 3.0,
                        "{sample_rate} {frequency_hz} Hz object {object}: {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn a_pickup_in_the_middle_hardly_has_the_even_modes() {
        let levels = |pickup| {
            let mut modal = ModalResonator::new(48_000.0);
            modal.set(&ModalSettings { pickup, ..SETTINGS }, 0);
            [0, 1, 2, 3].map(|index| modal.modes[index].gains.noise_burst)
        };
        let ([one, two, three, four], alone) = (levels(1.0), levels(0.0));
        assert!(two / one < 0.2 * alone[1] / alone[0]);
        assert!(four / three < 0.2 * alone[3] / alone[2]);
        assert!((three / one) / (alone[2] / alone[0]) > 0.99);
    }

    #[test]
    fn a_pickup_hears_each_mode_as_far_as_it_moves_there() {
        for pickup_position in [0.06, 0.21, 0.5] {
            let levels = |pickup| {
                let mut modal = ModalResonator::new(96_000.0);
                let settings = ModalSettings {
                    frequency_hz: 30.0,
                    pickup,
                    pickup_position,
                    ..SETTINGS
                };
                modal.set(&settings, 0);
                modal.modes.map(|mode| mode.gains.noise_burst)
            };
            let (with, alone) = (levels(1.0), levels(0.0));
            let heard = |index: usize| {
                let turn = PI * pickup_position * (index + 1) as f32;
                MIN_STRIKE + libm::sinf(turn).abs()
            };
            // The make-up gain is the same for all.
            let scale = with[0] / alone[0] / heard(0);
            for index in 0..MODES {
                let found = with[index] / alone[index] / scale;
                assert!(
                    (found - heard(index)).abs() < 0.002,
                    "{pickup_position} {index}: {found}, not {}",
                    heard(index)
                );
            }
        }
    }

    #[test]
    fn a_strike_is_as_loud_at_every_sample_rate() {
        let peaks = SAMPLE_RATES.map(|sample_rate| {
            let mut modal = ModalResonator::new(sample_rate);
            modal.set(&SETTINGS, 0);
            strike(sample_rate, |input| modal.next(input))
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        });
        for peak in peaks {
            assert!((peak / peaks[1] - 1.0).abs() < 0.1, "{peaks:?}");
        }
    }

    #[test]
    fn a_mode_that_leaves_the_audible_range_is_not_cut() {
        let mut modal = ModalResonator::new(48_000.0);
        modal.set(&SETTINGS, 0);
        strike(48_000.0, |input| modal.next(input));
        let level = |modal: &ModalResonator| {
            let Mode {
                real, imaginary, ..
            } = modal.modes[23];
            libm::hypotf(real, imaginary)
        };
        // From mode 24 of a string, 5 kHz, to 58 kHz.
        let before = level(&modal);
        modal.set(
            &ModalSettings {
                object: 1.0,
                ..SETTINGS
            },
            0,
        );
        assert_eq!(level(&modal), before);
        for _ in 0..960 {
            modal.next(Excitation::default());
        }
        assert!(level(&modal) < 1e-5 * before);
    }

    #[test]
    fn what_stays_the_same_is_kept_to_the_last_bit() {
        let steps = [
            (0.4, 0.28, 0.6),
            (0.4, 0.28, 0.9),
            (1.7, 0.28, 0.9),
            (1.7, 0.1, 0.2),
        ];
        let mut kept = ModalResonator::new(48_000.0);
        for (object, strike_position, damping_slope) in steps {
            let settings = ModalSettings {
                object,
                strike_position,
                damping_slope,
                ..SETTINGS
            };
            kept.set(&settings, 0);
            let mut fresh = ModalResonator::new(48_000.0);
            fresh.set(&settings, 0);
            for (kept, fresh) in kept.modes.iter().zip(&fresh.modes) {
                assert_eq!(
                    (kept.cos, kept.sin, kept.target),
                    (fresh.cos, fresh.sin, fresh.target)
                );
            }
        }
    }

    #[test]
    fn a_run_is_the_samples_one_by_one_to_the_last_bit() {
        for run in [2, 7, 32, 100] {
            let mut resonators = [(); 2].map(|()| ModalResonator::new(48_000.0));
            let [by_run, by_sample] = &mut resonators;
            // Ramps that end within a run, at its end and after it.
            for (step, ramp_samples) in [0, 32, 40, 5, 1].into_iter().enumerate() {
                let settings = ModalSettings {
                    object: 0.5 * step as f32,
                    ..SETTINGS
                };
                by_run.set(&settings, ramp_samples);
                by_sample.set(&settings, ramp_samples);
                let drive = Drive {
                    burst: 0.7,
                    held: 0.2,
                };
                let excitation: Vec<Excitation> = (0..run)
                    .map(|n| Excitation::noise(n as f32 / run as f32 - 0.3, drive))
                    .collect();
                let mut output = std::vec![0.0; run];
                by_run.render(&excitation, &mut output);
                for (excitation, output) in excitation.into_iter().zip(output) {
                    assert_eq!(by_sample.next(excitation), output, "{run} {step}");
                }
            }
        }
    }

    #[test]
    fn it_rings_as_long_as_asked() {
        let mut modal = ModalResonator::new(48_000.0);
        modal.set(
            &ModalSettings {
                ring_seconds: 0.5,
                ..SETTINGS
            },
            0,
        );
        let samples = strike(48_000.0, |input| modal.next(input));
        let peak = |from: usize| {
            samples[from..from + 480]
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        };
        // Late enough that only the first mode is left.
        let decibels = 20.0 * libm::log10f(peak(36_000) / peak(24_000));
        assert!((decibels + 30.0).abs() < 1.0, "{decibels} dB in 0.25 s");
    }
}
