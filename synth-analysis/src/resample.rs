//! Offline sample-rate conversion with a Kaiser-windowed sinc.
//!
//! The passband is flat to 0.9 of the lower Nyquist frequency and what would
//! alias is more than 80 dB down.

use crate::audio::Audio;

/// Zero crossings of the sinc on each side of the centre.
const HALF_CROSSINGS: usize = 64;
/// Table points between zero crossings.
const POINTS_PER_CROSSING: usize = 512;
/// Filter cutoff as a share of the lower Nyquist frequency.
const CUTOFF: f64 = 0.945;
/// Kaiser window shape: about 90 dB of stopband.
const KAISER_BETA: f64 = 8.96;

/// `audio` at `sample_rate`.
pub fn resample(audio: &Audio, sample_rate: u32) -> Audio {
    if audio.sample_rate == sample_rate {
        return audio.clone();
    }
    let table = kernel_table();
    Audio {
        sample_rate,
        channels: audio
            .channels
            .iter()
            .map(|channel| resample_channel(channel, audio.sample_rate, sample_rate, &table))
            .collect(),
    }
}

fn resample_channel(input: &[f32], from: u32, to: u32, table: &[f64]) -> Vec<f32> {
    let step = f64::from(from) / f64::from(to);
    let cutoff = CUTOFF * (1.0 / step).min(1.0);
    let reach = HALF_CROSSINGS as f64 / cutoff;
    let frames = (input.len() as f64 / step).round() as usize;
    (0..frames)
        .map(|frame| {
            let position = frame as f64 * step;
            let first = (position - reach).ceil().max(0.0) as usize;
            let last = ((position + reach).floor() as usize + 1).min(input.len());
            let mut sum = 0.0;
            for (index, sample) in input.iter().enumerate().take(last).skip(first) {
                let at = (position - index as f64).abs() * cutoff * POINTS_PER_CROSSING as f64;
                let below = at as usize;
                if below + 1 < table.len() {
                    let weight =
                        table[below] + (table[below + 1] - table[below]) * (at - below as f64);
                    sum += f64::from(*sample) * weight;
                }
            }
            (sum * cutoff) as f32
        })
        .collect()
}

/// One side of the windowed sinc, from the centre out.
fn kernel_table() -> Vec<f64> {
    let points = HALF_CROSSINGS * POINTS_PER_CROSSING;
    let scale = bessel_i0(KAISER_BETA);
    (0..=points)
        .map(|point| {
            let crossings = point as f64 / POINTS_PER_CROSSING as f64;
            let sinc = if point == 0 {
                1.0
            } else {
                let angle = std::f64::consts::PI * crossings;
                angle.sin() / angle
            };
            let across = point as f64 / points as f64;
            let window = bessel_i0(KAISER_BETA * (1.0 - across * across).max(0.0).sqrt()) / scale;
            sinc * window
        })
        .collect()
}

/// Modified Bessel function of the first kind, order zero.
fn bessel_i0(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use crate::{
        audio::{Audio, db, rms},
        resample::resample,
    };

    #[test]
    fn a_tone_survives_conversion_both_ways() {
        for (from, to, hz) in [
            (44_100, 48_000, 1_000.0),
            (44_100, 48_000, 19_500.0),
            (96_000, 48_000, 15_000.0),
            (48_000, 44_100, 440.0),
        ] {
            let out = resample(&tone(from, hz), to);
            assert_eq!(out.sample_rate, to);
            assert_eq!(out.frames(), to as usize);
            let ideal = tone(to, hz);
            let error: Vec<f32> = middle(out.left())
                .iter()
                .zip(middle(ideal.left()))
                .map(|(out, ideal)| out - ideal)
                .collect();
            let level = db(rms(&error)) - db(rms(middle(ideal.left())));
            assert!(level < -55.0, "{from}->{to} at {hz} Hz: error {level} dB");
        }
    }

    #[test]
    fn what_would_alias_is_removed() {
        let out = resample(&tone(96_000, 30_000.0), 48_000);
        let level = db(rms(middle(out.left()))) - db(rms(middle(tone(96_000, 30_000.0).left())));
        assert!(level < -80.0, "alias {level} dB");
    }

    #[test]
    fn the_same_rate_is_untouched() {
        let audio = tone(48_000, 100.0);
        assert_eq!(resample(&audio, 48_000), audio);
    }

    fn tone(rate: u32, hz: f64) -> Audio {
        let samples = (0..rate)
            .map(|index| (0.5 * (TAU * hz * f64::from(index) / f64::from(rate)).sin()) as f32)
            .collect();
        Audio::mono_from(rate, samples)
    }

    /// Away from the edges, where the filter has no neighbours.
    fn middle(samples: &[f32]) -> &[f32] {
        &samples[samples.len() / 4..samples.len() * 3 / 4]
    }
}
