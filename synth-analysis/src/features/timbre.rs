//! Spectral balance, brightness over time and how much of the sound is noise.

use crate::{
    features::NoteSpan,
    stats::{Modulation, modulation},
    stft::Stft,
};

/// Log-spaced bands of the long-term spectrum.
pub const BAND_COUNT: usize = 32;
pub const BAND_LOW_HZ: f32 = 30.0;
pub const BAND_HIGH_HZ: f32 = 16_000.0;
/// Bands are not reported below this, relative to the note's total.
pub const FLOOR_DB: f32 = -60.0;
/// Noise is not reported below this: about what the analysis window leaks from
/// the harmonics themselves.
pub const NOISE_FLOOR_DB: f32 = -36.0;
/// Step of the brightness track.
pub const BRIGHTNESS_STEP_S: f32 = 0.01;
const BRIGHTNESS_WINDOW: usize = 2_048;
const BAND_WINDOW: usize = 4_096;
/// Pitches below this need a longer window to separate harmonics from noise.
const NOISE_LONG_BELOW_HZ: f32 = 100.0;
/// Bins each side of a harmonic that are counted as the harmonic.
const HARMONIC_BINS: f32 = 2.5;
/// Frames this far below the loudest have no meaningful brightness.
const QUIET_DB: f32 = 45.0;
/// Smallest brightness oscillation worth reporting, in semitones.
const LEAST_WOBBLE: f32 = 1.0;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timbre {
    /// dB of each band over the held part, relative to the total.
    pub bands: Vec<f32>,
    /// Spectral centroid in semitones above 440 Hz, every
    /// [`BRIGHTNESS_STEP_S`]; `None` where it is too quiet to say.
    pub brightness: Vec<Option<f32>>,
    /// Centroid over the held part.
    pub centroid_hz: f32,
    /// Energy between the harmonics, relative to the total.
    pub noise_db: f32,
    /// Depth in semitones of centroid.
    pub wobble: Option<Modulation>,
}

pub fn timbre(span: &NoteSpan<'_>, hz: f32) -> Timbre {
    let rate = span.rate;
    let hop = (BRIGHTNESS_STEP_S * rate as f32) as usize;
    let held = &span.samples[..span.held.max(1).min(span.samples.len())];

    let spectrum = held_spectrum(held, BAND_WINDOW, hop);
    let bin_hz = rate as f32 / BAND_WINDOW as f32;
    let total: f64 = spectrum.iter().skip(1).sum::<f64>().max(1e-20);
    let centroid_hz = (spectrum
        .iter()
        .enumerate()
        .skip(1)
        .map(|(bin, power)| bin as f64 * f64::from(bin_hz) * power)
        .sum::<f64>()
        / total) as f32;

    let frames = Stft::forward(span.samples, BRIGHTNESS_WINDOW, hop);
    let short_bin_hz = rate as f32 / BRIGHTNESS_WINDOW as f32;
    let moments: Vec<(f32, f32)> = (0..frames.frames)
        .map(|frame| {
            let (mut power, mut weighted) = (0.0, 0.0);
            for (bin, value) in frames.frame(frame).iter().enumerate().skip(1) {
                power += value.norm_sqr();
                weighted += value.norm_sqr() * bin as f32 * short_bin_hz;
            }
            (power, weighted / power.max(1e-20))
        })
        .collect();
    let loudest = moments.iter().map(|moment| moment.0).fold(0.0, f32::max);
    let quiet = loudest * 10.0f32.powf(-QUIET_DB / 10.0);
    let brightness: Vec<Option<f32>> = moments
        .iter()
        .map(|(power, centroid)| (*power > quiet).then(|| 12.0 * (centroid / 440.0).log2()))
        .collect();
    // Away from the attack and the release, where it moves for other reasons.
    let edge = 6;
    let steady: Vec<f32> = brightness
        .iter()
        .take((span.held / hop).saturating_sub(edge))
        .skip(edge)
        .copied()
        .flatten()
        .collect();

    Timbre {
        bands: bands(&spectrum, bin_hz, total),
        brightness,
        centroid_hz,
        noise_db: noise_db(held, rate, hz, hop),
        wobble: modulation(&steady, BRIGHTNESS_STEP_S, LEAST_WOBBLE),
    }
}

/// Centre frequency of a band.
pub fn band_hz(band: usize) -> f32 {
    BAND_LOW_HZ * (BAND_HIGH_HZ / BAND_LOW_HZ).powf((band as f32 + 0.5) / BAND_COUNT as f32)
}

/// Mean power per bin over the frames of the held part.
fn held_spectrum(held: &[f32], window: usize, hop: usize) -> Vec<f64> {
    let stft = Stft::forward(held, window, hop);
    let mut power = vec![0.0f64; stft.bins];
    for frame in 0..stft.frames {
        for (sum, value) in power.iter_mut().zip(stft.frame(frame)) {
            *sum += f64::from(value.norm_sqr());
        }
    }
    power.iter_mut().for_each(|sum| *sum /= stft.frames as f64);
    power
}

fn bands(spectrum: &[f64], bin_hz: f32, total: f64) -> Vec<f32> {
    let edge = |band: usize| {
        BAND_LOW_HZ * (BAND_HIGH_HZ / BAND_LOW_HZ).powf(band as f32 / BAND_COUNT as f32)
    };
    (0..BAND_COUNT)
        .map(|band| {
            let first = ((edge(band) / bin_hz) as usize).clamp(1, spectrum.len() - 1);
            let last = ((edge(band + 1) / bin_hz) as usize).clamp(first + 1, spectrum.len());
            let power: f64 = spectrum[first..last].iter().sum();
            ((10.0 * (power / total).max(1e-20).log10()) as f32).max(FLOOR_DB)
        })
        .collect()
}

fn noise_db(held: &[f32], rate: u32, hz: f32, hop: usize) -> f32 {
    let window = if hz < NOISE_LONG_BELOW_HZ {
        2 * BAND_WINDOW
    } else {
        BAND_WINDOW
    };
    // Frames that run past the note see its ends as noise, so stay inside it.
    let spectrum = if held.len() >= window + hop {
        let stft = Stft::forward(held, window, hop);
        let margin = (window / 2).div_ceil(hop);
        let mut power = vec![0.0f64; stft.bins];
        for frame in margin..stft.frames.saturating_sub(margin) {
            for (sum, value) in power.iter_mut().zip(stft.frame(frame)) {
                *sum += f64::from(value.norm_sqr());
            }
        }
        power
    } else {
        held_spectrum(held, window, hop)
    };
    let spacing = hz * window as f32 / rate as f32;
    let (mut total, mut between) = (0.0, 0.0);
    for (bin, power) in spectrum.iter().enumerate().skip(1) {
        total += power;
        let nearest = (bin as f32 / spacing).round().max(1.0) * spacing;
        if (bin as f32 - nearest).abs() > HARMONIC_BINS {
            between += power;
        }
    }
    ((10.0 * (between / total.max(1e-20)).max(1e-20).log10()) as f32).max(NOISE_FLOOR_DB)
}
