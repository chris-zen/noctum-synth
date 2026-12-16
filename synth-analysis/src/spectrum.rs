//! Windows and spectra.

use rustfft::{FftPlanner, num_complex::Complex};

/// Hann window of period `size`, for overlapping analysis frames.
pub fn hann_periodic(size: usize) -> Vec<f32> {
    (0..size)
        .map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / size as f32).cos())
        .collect()
}

/// Symmetric Hann window, for measuring one segment at a time.
pub fn hann_window(size: usize) -> Vec<f64> {
    if size <= 1 {
        return vec![1.0; size];
    }
    (0..size)
        .map(|index| {
            0.5 - 0.5 * (2.0 * std::f64::consts::PI * index as f64 / (size - 1) as f64).cos()
        })
        .collect()
}

/// One-sided power spectrum averaged over segments.
pub struct WelchSpectrum {
    pub bin_hz: f64,
    pub power: Vec<f64>,
    pub segments: usize,
}

pub fn welch_power_spectrum(
    samples: &[f32],
    sample_rate_hz: f64,
    segment_size: usize,
    overlap_fraction: f64,
) -> Option<WelchSpectrum> {
    if samples.len() < segment_size || segment_size < 8 {
        return None;
    }
    let hop = ((segment_size as f64) * (1.0 - overlap_fraction.clamp(0.0, 0.9))).round() as usize;
    if hop == 0 {
        return None;
    }
    let window = hann_window(segment_size);
    let window_power: f64 = window.iter().map(|w| w * w).sum();
    if window_power <= 0.0 {
        return None;
    }
    let bin_count = segment_size / 2 + 1;
    let mut accumulator = vec![0.0f64; bin_count];
    let mut segments = 0usize;
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(segment_size);
    let mut buffer = vec![Complex { re: 0.0, im: 0.0 }; segment_size];

    let mut start = 0usize;
    while start + segment_size <= samples.len() {
        for (index, sample) in samples[start..start + segment_size].iter().enumerate() {
            buffer[index] = Complex {
                re: f64::from(*sample) * window[index],
                im: 0.0,
            };
        }
        fft.process(&mut buffer);
        for (bin, value) in accumulator.iter_mut().enumerate().take(bin_count) {
            let scale = if bin == 0 || bin == segment_size / 2 {
                1.0
            } else {
                2.0
            };
            *value += scale * value_norm_sqr(&buffer[bin]);
        }
        segments += 1;
        start += hop;
    }
    if segments == 0 {
        return None;
    }
    let norm = segments as f64 * window_power;
    for value in accumulator.iter_mut() {
        *value /= norm;
    }
    Some(WelchSpectrum {
        bin_hz: sample_rate_hz / segment_size as f64,
        power: accumulator,
        segments,
    })
}

fn value_norm_sqr(value: &Complex<f64>) -> f64 {
    value.re * value.re + value.im * value.im
}
