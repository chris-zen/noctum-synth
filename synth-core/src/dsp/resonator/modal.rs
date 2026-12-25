//! Modal body: a bank of decaying sine resonators, one per mode of the object.

use synth_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        exciter::{Excitation, REFERENCE_SAMPLE_RATE},
        resonator::{ring_factor, rotation},
    },
    math::{F32, PI},
};

const MODES: usize = 24;
/// Seconds in which a mode that leaves the audible range falls by 60 dB.
const LEAVING_RING_SECONDS: f32 = 0.01;
const OUTPUT_GAIN: f32 = 0.012;
/// A saw's edge drives the modes far harder than noise does.
const TONAL_GAIN: f32 = 0.35;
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
                16.0, 17.0, 18.0, 19.0, 20.0, 21.0, 22.0, 23.0, 24.0,
            ],
            Self::Bar => &[
                1.0, 2.756, 5.404, 8.933, 13.34, 18.64, 24.81, 31.87, 39.81, 48.65, 58.36, 68.97,
                80.46, 92.84, 106.1, 120.3, 135.3, 151.2, 168.0, 185.7, 204.3, 223.7, 244.1, 265.3,
            ],
            // Zeros of the Bessel functions.
            Self::Membrane => &[
                1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501, 3.6, 3.652, 4.06, 4.154,
                4.231, 4.601, 4.61, 4.832, 4.903, 5.131, 5.412, 5.54, 5.553, 5.65, 5.977, 6.019,
            ],
            Self::Plate => &[
                1.0, 2.5, 4.0, 5.0, 6.5, 8.5, 9.0, 10.0, 12.5, 13.0, 14.5, 16.0, 17.0, 18.5, 20.0,
                20.5, 22.5, 25.0, 26.0, 26.5, 29.0, 30.5, 32.0, 34.0,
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
    /// How much sooner higher modes die: a mode of ratio `r` rings
    /// `r^damping_slope` times shorter.
    pub damping_slope: f32,
    /// How much quieter higher modes start: by `r^gain_slope`.
    pub gain_slope: f32,
    /// Where the object is struck, along its length from 0 to 1.
    pub strike_position: f32,
}

pub struct ModalResonator {
    sample_rate: f32,
    settings: Option<ModalSettings>,
    modes: [Mode; MODES],
}

impl ModalResonator {
    /// A silent bank that needs [`Self::set`] before it plays.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            settings: None,
            modes: [Mode::default(); MODES],
        }
    }

    /// Applies new settings. They change how the modes turn and what they take
    /// in, not how loud they are, so a jump makes no step in the sound.
    #[control_rate]
    pub fn set(&mut self, settings: &ModalSettings) {
        if self.settings == Some(*settings) {
            return;
        }
        self.settings = Some(*settings);
        let last = ModalObject::ALL.len() - 1;
        let object = settings.object.clamp(0.0, last as f32);
        let first = (object as usize).min(last - 1);
        let blend = object - first as f32;
        let lower = ModalObject::ALL[first].ratios();
        let upper = ModalObject::ALL[first + 1].ratios();
        let rate = REFERENCE_SAMPLE_RATE / self.sample_rate;

        for (index, mode) in self.modes.iter_mut().enumerate() {
            let ratio = lower[index] * F32(upper[index] / lower[index]).powf(F32(blend)).as_f32();
            let highest = 0.45 * self.sample_rate;
            let is_audible = settings.frequency_hz * ratio < highest;
            let frequency = (settings.frequency_hz * ratio).min(highest);
            let mut ring = settings.ring_seconds / F32(ratio).powf(F32(settings.damping_slope)).0;
            if !is_audible {
                // It takes nothing in, and a cut would click.
                ring = ring.min(LEAVING_RING_SECONDS);
            }
            let radius = ring_factor(1.0 / self.sample_rate, ring);
            let (sin, cos, _) = rotation(frequency, self.sample_rate);
            mode.cos = radius * cos;
            mode.sin = radius * sin;

            let swing = F32(PI * settings.strike_position * (index + 1) as f32)
                .sin()
                .as_f32()
                .abs();
            let gain = if is_audible {
                (MIN_STRIKE + swing) / F32(ratio).powf(F32(settings.gain_slope)).0
            } else {
                0.0
            };
            let loss = 1.0 - radius;
            // A mode adds up the samples of a burst: more of them at a higher
            // rate. A held input builds up until it makes up for the loss.
            mode.burst_gain = gain * rate;
            mode.held_tonal_gain = gain * 2.0 * loss;
            mode.held_noise_gain = gain * F32(loss * rate).sqrt().as_f32();
        }
    }

    pub fn clear(&mut self) {
        for mode in &mut self.modes {
            mode.real = 0.0;
            mode.imaginary = 0.0;
        }
    }

    #[audio_rate]
    pub fn next(&mut self, excitation: Excitation) -> f32 {
        let Excitation { tonal, noise } = excitation;
        let burst = TONAL_GAIN * tonal.burst + noise.burst;
        let held_tonal = TONAL_GAIN * tonal.held;
        let mut output = 0.0;
        for mode in &mut self.modes {
            let input = mode.burst_gain * burst
                + mode.held_tonal_gain * held_tonal
                + mode.held_noise_gain * noise.held;
            let real = mode.cos * mode.real - mode.sin * mode.imaginary + input;
            mode.imaginary = mode.sin * mode.real + mode.cos * mode.imaginary;
            mode.real = real;
            output += mode.imaginary;
        }
        OUTPUT_GAIN * output
    }
}

/// A point that turns at the mode's frequency and falls towards the centre.
#[derive(Clone, Copy, Default)]
struct Mode {
    /// Turn per sample, scaled by the loss.
    cos: f32,
    sin: f32,
    burst_gain: f32,
    held_tonal_gain: f32,
    held_noise_gain: f32,
    real: f32,
    imaginary: f32,
}

#[cfg(test)]
mod tests {
    use crate::dsp::resonator::testing::{SAMPLE_RATES, cents_off, strike};

    use super::*;

    const SETTINGS: ModalSettings = ModalSettings {
        frequency_hz: 220.0,
        object: 0.0,
        ring_seconds: 4.0,
        damping_slope: 0.6,
        gain_slope: 0.4,
        strike_position: 0.28,
    };

    #[test]
    fn the_first_mode_is_in_tune_for_every_object_and_sample_rate() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [55.0, 440.0, 4_186.0] {
                for object in [0.0, 1.0, 1.5, 3.0] {
                    let mut modal = ModalResonator::new(sample_rate);
                    modal.set(&ModalSettings {
                        frequency_hz,
                        object,
                        ..SETTINGS
                    });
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
    fn a_strike_is_as_loud_at_every_sample_rate() {
        let peaks = SAMPLE_RATES.map(|sample_rate| {
            let mut modal = ModalResonator::new(sample_rate);
            modal.set(&SETTINGS);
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
        modal.set(&SETTINGS);
        strike(48_000.0, |input| modal.next(input));
        let level = |modal: &ModalResonator| {
            let Mode {
                real, imaginary, ..
            } = modal.modes[23];
            libm::hypotf(real, imaginary)
        };
        // From mode 24 of a string, 5 kHz, to 58 kHz.
        let before = level(&modal);
        modal.set(&ModalSettings {
            object: 1.0,
            ..SETTINGS
        });
        assert_eq!(level(&modal), before);
        for _ in 0..960 {
            modal.next(Excitation::default());
        }
        assert!(level(&modal) < 1e-5 * before);
    }

    #[test]
    fn it_rings_as_long_as_asked() {
        let mut modal = ModalResonator::new(48_000.0);
        modal.set(&ModalSettings {
            ring_seconds: 0.5,
            ..SETTINGS
        });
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
