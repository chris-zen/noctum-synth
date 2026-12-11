//! The strength of each harmonic, at a few moments of a note.

use crate::features::NoteSpan;

/// Moments measured, as shares of the held part.
pub const SLICE_CENTRES: [f32; 4] = [0.08, 0.25, 0.55, 0.85];
/// Most harmonics measured.
pub const MAX_HARMONICS: usize = 40;
/// Harmonics are not reported below this, relative to the slice's total.
pub const HARMONIC_FLOOR_DB: f32 = -60.0;
/// A measurement window holds this many periods and lasts at least this long.
const WINDOW_PERIODS: f32 = 6.0;
const WINDOW_LEAST_S: f32 = 0.04;
/// Harmonics above this share of the sample rate are left out.
const HIGHEST: f32 = 0.45;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HarmonicSlices {
    /// One per [`SLICE_CENTRES`] entry: dB of each harmonic relative to the
    /// total of all of them, the fundamental first.
    pub levels: Vec<Vec<f32>>,
}

pub fn harmonic_slices(span: &NoteSpan<'_>, hz: f32) -> HarmonicSlices {
    let rate = span.rate as f32;
    let window = ((WINDOW_PERIODS / hz).max(WINDOW_LEAST_S) * rate) as usize;
    let window = window.min(span.held.max(1));
    let count = ((HIGHEST * rate / hz) as usize).min(MAX_HARMONICS);
    let levels = SLICE_CENTRES
        .iter()
        .map(|centre| {
            let middle = (span.held as f32 * centre) as usize;
            let start = middle
                .saturating_sub(window / 2)
                .min(span.samples.len().saturating_sub(window));
            let samples = &span.samples[start..(start + window).min(span.samples.len())];
            let power: Vec<f64> = (1..=count)
                .map(|harmonic| power_at(samples, rate, hz * harmonic as f32))
                .collect();
            let total: f64 = power.iter().sum::<f64>().max(1e-20);
            power
                .iter()
                .map(|power| ((10.0 * (power / total).log10()) as f32).max(HARMONIC_FLOOR_DB))
                .collect()
        })
        .collect();
    HarmonicSlices { levels }
}

/// Power of the sinusoid at `hz` in a Hann-windowed stretch.
fn power_at(samples: &[f32], rate: f32, hz: f32) -> f64 {
    let step = std::f64::consts::TAU * f64::from(hz / rate);
    let (sin_step, cos_step) = step.sin_cos();
    let (mut sine, mut cosine) = (0.0f64, 1.0f64);
    let (mut real, mut imaginary, mut weights) = (0.0f64, 0.0f64, 0.0f64);
    let window_step = std::f64::consts::TAU / samples.len().max(1) as f64;
    for (index, sample) in samples.iter().enumerate() {
        let weight = 0.5 - 0.5 * (window_step * index as f64).cos();
        let value = f64::from(*sample) * weight;
        real += value * cosine;
        imaginary += value * sine;
        weights += weight;
        // Rotate instead of calling sin and cos for every sample.
        (sine, cosine) = (
            sine * cos_step + cosine * sin_step,
            cosine * cos_step - sine * sin_step,
        );
    }
    let amplitude = 2.0 * real.hypot(imaginary) / weights.max(1e-20);
    amplitude * amplitude / 2.0
}
