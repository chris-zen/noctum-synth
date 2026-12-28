use serde::{Deserialize, Serialize};

pub use noctum_analysis::{
    pitch::{FrequencyPoint, frequency_trajectory},
    spectrum::{WelchSpectrum, hann_window, welch_power_spectrum},
    stats::{autocorrelation, linear_fit, mean_f64, std_f64},
};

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
