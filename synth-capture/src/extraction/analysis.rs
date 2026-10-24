use num_complex::Complex;
use rustfft::FftPlanner;
use serde::{Deserialize, Serialize};

use crate::{
    domain::{CaptureCase, ParameterSetting},
    project::ProjectDocument,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtractionProvenance {
    pub project_id: String,
    pub target_id: String,
    pub target_revision: String,
    pub adapter_revision: String,
    pub mapping_fingerprint: String,
    pub protocol_id: String,
    pub protocol_revision: String,
    pub scientific_fingerprint: String,
    pub sample_rate_hz: u32,
}

pub fn provenance(document: &ProjectDocument, sample_rate_hz: u32) -> ExtractionProvenance {
    ExtractionProvenance {
        project_id: document.project_id.clone(),
        target_id: document.target.id.clone(),
        target_revision: document.target.revision.clone(),
        adapter_revision: document.target.adapter_revision.clone(),
        mapping_fingerprint: document.target.mapping_fingerprint.clone(),
        protocol_id: document.protocol.id.clone(),
        protocol_revision: document.protocol.revision.clone(),
        scientific_fingerprint: document.scientific_fingerprint.clone(),
        sample_rate_hz,
    }
}

pub fn case_setting<'a, T>(
    case: &'a CaptureCase,
    select: impl Fn(&'a ParameterSetting) -> Option<T>,
) -> Option<T> {
    case.settings.iter().find_map(select)
}

pub fn mean_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

pub fn std_f64(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let mean = mean_f64(values);
    let variance = values
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / (values.len() - 1) as f64;
    variance.sqrt()
}

pub fn autocorrelation(values: &[f64], lag: usize) -> f64 {
    if values.len() <= lag + 1 {
        return 0.0;
    }
    let mean = mean_f64(values);
    let mut numerator = 0.0;
    let mut denominator = 0.0;
    for (index, value) in values.iter().enumerate() {
        denominator += (value - mean).powi(2);
        if index + lag < values.len() {
            numerator += (value - mean) * (values[index + lag] - mean);
        }
    }
    if denominator.abs() < 1e-30 {
        return 0.0;
    }
    numerator / denominator
}

pub fn linear_fit(xs: &[f64], ys: &[f64]) -> Option<(f64, f64, f64)> {
    if xs.len() != ys.len() || xs.len() < 2 {
        return None;
    }
    let n = xs.len() as f64;
    let mean_x = mean_f64(xs);
    let mean_y = mean_f64(ys);
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for (x, y) in xs.iter().zip(ys.iter()) {
        sxx += (x - mean_x).powi(2);
        sxy += (x - mean_x) * (y - mean_y);
    }
    if sxx.abs() < 1e-30 {
        return None;
    }
    let slope = sxy / sxx;
    let intercept = mean_y - slope * mean_x;
    let residual_rms = {
        let sum_sq = xs
            .iter()
            .zip(ys.iter())
            .map(|(x, y)| (y - (slope * x + intercept)).powi(2))
            .sum::<f64>();
        (sum_sq / n).sqrt()
    };
    Some((slope, intercept, residual_rms))
}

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

pub struct FrequencyPoint {
    pub time_secs: f64,
    pub frequency_hz: f64,
}

pub fn frequency_trajectory(
    samples: &[f32],
    sample_rate_hz: f64,
    window_frames: usize,
    hop_frames: usize,
    expected_frequency: Option<f64>,
    estimator: impl Fn(&[f32], f64, Option<f64>) -> Result<f64, crate::extraction::ExtractionError>,
) -> Vec<FrequencyPoint> {
    let mut points = Vec::new();
    if window_frames == 0 || hop_frames == 0 || samples.len() < window_frames {
        return points;
    }
    let mut start = 0usize;
    while start + window_frames <= samples.len() {
        if let Ok(frequency) = estimator(
            &samples[start..start + window_frames],
            sample_rate_hz,
            expected_frequency,
        ) && frequency > 0.0
        {
            points.push(FrequencyPoint {
                time_secs: (start + window_frames / 2) as f64 / sample_rate_hz,
                frequency_hz: frequency,
            });
        }
        start += hop_frames;
    }
    points
}

pub fn onset_latency_secs(
    samples: &[f32],
    sample_rate_hz: f64,
    noise_floor_rms: f64,
) -> Option<f64> {
    let threshold = (noise_floor_rms * 10.0).max(1e-5);
    let block = ((sample_rate_hz * 0.001) as usize).max(16);
    let mut index = 0usize;
    while index + block <= samples.len() {
        let mut sum_sq = 0.0f64;
        for sample in &samples[index..index + block] {
            sum_sq += f64::from(*sample) * f64::from(*sample);
        }
        let rms = (sum_sq / block as f64).sqrt();
        if rms > threshold {
            return Some(index as f64 / sample_rate_hz);
        }
        index += block;
    }
    None
}

pub fn rms_f64(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|sample| f64::from(*sample) * f64::from(*sample))
        .sum();
    (sum_sq / samples.len() as f64).sqrt()
}

pub fn rms_dbfs(samples: &[f32]) -> f64 {
    let rms = rms_f64(samples);
    if rms <= 0.0 {
        return f64::NEG_INFINITY;
    }
    20.0 * rms.log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f64, sample_rate: f64, frames: usize, amplitude: f64) -> Vec<f32> {
        (0..frames)
            .map(|index| {
                (2.0 * std::f64::consts::PI * frequency * index as f64 / sample_rate).sin() as f32
                    * amplitude as f32
            })
            .collect()
    }

    #[test]
    fn linear_fit_recovers_slope_and_intercept() {
        let xs: Vec<f64> = (0..10).map(|x| x as f64).collect();
        let ys: Vec<f64> = xs.iter().map(|x| 2.0 * x + 1.0).collect();
        let (slope, intercept, residual) = linear_fit(&xs, &ys).unwrap();
        assert!((slope - 2.0).abs() < 1e-9);
        assert!((intercept - 1.0).abs() < 1e-9);
        assert!(residual < 1e-9);
    }

    #[test]
    fn welch_spectrum_peaks_at_signal_frequency() {
        let sample_rate = 96_000.0;
        let samples = sine(1_000.0, sample_rate, 96_000, 0.5);
        let spectrum = welch_power_spectrum(&samples, sample_rate, 8_192, 0.5).unwrap();
        let peak_bin = spectrum
            .power
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        let peak_hz = peak_bin as f64 * spectrum.bin_hz;
        assert!((peak_hz - 1_000.0).abs() < 2.0 * spectrum.bin_hz);
        assert!(spectrum.segments >= 10);
    }

    #[test]
    fn onset_latency_detects_delayed_signal() {
        let sample_rate = 96_000.0;
        let mut samples = vec![0.0f32; 9_600];
        samples.extend(sine(440.0, sample_rate, 9_600, 0.5));
        let latency = onset_latency_secs(&samples, sample_rate, 1e-4).unwrap();
        assert!((latency - 0.1).abs() < 0.002);
    }

    #[test]
    fn onset_latency_none_for_silence() {
        let samples = vec![0.0f32; 9_600];
        assert!(onset_latency_secs(&samples, 96_000.0, 1e-4).is_none());
    }

    #[test]
    fn frequency_trajectory_tracks_modulation() {
        let sample_rate = 96_000.0;
        let frames = 96_000;
        let samples: Vec<f32> = (0..frames)
            .map(|index| {
                let t = index as f64 / sample_rate;
                let frequency = 440.0 + 20.0 * (2.0 * std::f64::consts::PI * 5.0 * t).sin();
                (2.0 * std::f64::consts::PI * frequency * t).sin() as f32 * 0.3
            })
            .collect();
        let points = frequency_trajectory(
            &samples,
            sample_rate,
            4_096,
            2_048,
            Some(440.0),
            crate::extraction::estimate_frequency,
        );
        assert!(points.len() > 20);
        let min = points
            .iter()
            .map(|p| p.frequency_hz)
            .fold(f64::INFINITY, f64::min);
        let max = points
            .iter()
            .map(|p| p.frequency_hz)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(min < 435.0);
        assert!(max > 445.0);
    }

    #[test]
    fn autocorrelation_of_periodic_series_is_high_at_period() {
        let values: Vec<f64> = (0..200)
            .map(|index| (2.0 * std::f64::consts::PI * index as f64 / 20.0).sin())
            .collect();
        assert!(autocorrelation(&values, 20) > 0.9);
        assert!(autocorrelation(&values, 10).abs() < 0.2 || autocorrelation(&values, 10) < 0.0);
    }
}
