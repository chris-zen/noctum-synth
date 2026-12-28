//! Resonators that ring when an [exciter](crate::dsp::exciter) drives them.
//!
//! A resonator takes one [`Excitation`](crate::dsp::exciter::Excitation) per
//! sample and is tuned in hertz, with its ring as the seconds its fundamental
//! takes to fall by 60 dB. One that needs delay memory borrows it on every
//! call, as the [effects](crate::dsp::effects) do.

mod comb;
mod feedback_loop;
#[cfg(feature = "filter-ota-lite")]
mod filter;
mod modal;
mod string;
mod tube;

pub use comb::{CombResonator, CombSettings};
#[cfg(feature = "filter-ota-lite")]
pub use filter::{FilterMode, FilterPeak, FilterResonator, FilterResonatorSettings};
pub use modal::{ModalObject, ModalResonator, ModalSettings};
pub use string::{WaveguideString, WaveguideStringSettings};
pub use tube::{TubeResonator, TubeSettings};

use crate::math::{F32, TAU};

/// 60 dB as a natural logarithm of an amplitude.
const SIXTY_DECIBELS: f32 = 3.0 * core::f32::consts::LN_10;

/// Factor after `seconds` of a sound that falls by 60 dB in `ring_seconds`.
///
/// Computed in full precision in every build: a resonator multiplies by it
/// thousands of times.
fn ring_factor(seconds: f32, ring_seconds: f32) -> f32 {
    libm::expf(-SIXTY_DECIBELS * seconds / ring_seconds.max(1e-3))
}

/// Sine and cosine of the angle that `frequency_hz` turns per sample, and that
/// angle in radians.
fn rotation(frequency_hz: f32, sample_rate: f32) -> (f32, f32, f32) {
    let angle = TAU * frequency_hz / sample_rate;
    let (sin, cos) = F32(angle).accurate_sin_cos();
    (sin.as_f32(), cos.as_f32(), angle)
}

#[cfg(test)]
mod testing {
    extern crate std;

    use std::vec::Vec;

    use crate::dsp::exciter::{Drive, Excitation};

    pub const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];

    /// The resonator's answer to a click that is short enough to reach high notes.
    pub fn strike(sample_rate: f32, mut next: impl FnMut(Excitation) -> f32) -> Vec<f32> {
        let click = (0.0001 * sample_rate) as usize;
        (0..sample_rate as usize)
            .map(|index| {
                let level = if index < click { 0.5 } else { 0.0 };
                next(Excitation::noise(
                    level,
                    Drive {
                        burst: 1.0,
                        held: 0.0,
                    },
                ))
            })
            .collect()
    }

    /// Cents from `expected` to the strongest frequency within a semitone.
    pub fn cents_off(samples: &[f32], expected: f32, sample_rate: f32) -> f32 {
        let power = |cents: f32| {
            let hertz = f64::from(expected) * libm::exp2(f64::from(cents) / 1200.0);
            let step = core::f64::consts::TAU * hertz / f64::from(sample_rate);
            let window = core::f64::consts::TAU / samples.len() as f64;
            let (mut real, mut imaginary) = (0.0, 0.0);
            for (index, sample) in samples.iter().enumerate() {
                let index = index as f64;
                let level = f64::from(*sample) * (0.5 - 0.5 * libm::cos(window * index));
                real += level * libm::cos(step * index);
                imaginary += level * libm::sin(step * index);
            }
            real * real + imaginary * imaginary
        };
        let strongest = |centre: f32, step: f32| {
            (-10..=10)
                .map(|offset| centre + step * offset as f32)
                .map(|cents| (cents, power(cents)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(centre, |(cents, _)| cents)
        };
        strongest(strongest(0.0, 10.0), 1.0)
    }
}
