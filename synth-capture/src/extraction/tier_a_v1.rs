use std::{collections::BTreeMap, path::Path};

use num_complex::Complex;
use rustfft::FftPlanner;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    audio::stimulus::{StimulusProvenance, chain_stimulus},
    domain::{CaptureCase, EnvelopeSetting, ParameterSetting},
    extraction::{
        CaptureExtractor, ExtractionError, ExtractionSummary, ExtractorDescriptor,
        oscillator_static_v1::{ensure_project_complete, extract_pitch},
        wav_reader,
    },
    project::{CaptureProject, sha256_file},
    protocols::{
        AMP_ENV_SHAPE_V1_ID, CHAIN_LOOPBACK_V1_ID, CONTROL_LAW_CUTOFF_V1_ID,
        CONTROL_LAW_PITCH_V1_ID, CONTROL_LAW_RESONANCE_V1_ID, FILTER_ENV_SHAPE_V1_ID,
        LFO_RATE_LAW_V1_ID, OSCILLATOR_PWM_STATIC_V1_ID, ProtocolDescriptor,
    },
    targets::native_value_for,
};

pub const TIER_A_EXTRACTOR_ID: &str = "tier-a-characterisation-v1";
pub const TIER_A_EXTRACTOR_REVISION: u32 = 2;

const SUPPORTED_PROTOCOLS: &[&str] = &[
    CHAIN_LOOPBACK_V1_ID,
    CONTROL_LAW_PITCH_V1_ID,
    CONTROL_LAW_CUTOFF_V1_ID,
    CONTROL_LAW_RESONANCE_V1_ID,
    OSCILLATOR_PWM_STATIC_V1_ID,
    AMP_ENV_SHAPE_V1_ID,
    FILTER_ENV_SHAPE_V1_ID,
    LFO_RATE_LAW_V1_ID,
];

#[derive(Clone, Debug, Default)]
pub struct TierAExtractorV1;

impl CaptureExtractor for TierAExtractorV1 {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: TIER_A_EXTRACTOR_ID.to_string(),
            revision: TIER_A_EXTRACTOR_REVISION.to_string(),
        }
    }

    fn supports(&self, protocol: &ProtocolDescriptor) -> bool {
        SUPPORTED_PROTOCOLS.contains(&protocol.id.as_str())
    }

    fn extract(
        &self,
        project: &CaptureProject,
        output: &Path,
    ) -> Result<ExtractionSummary, ExtractionError> {
        let document = project.document();
        if !self.supports(&document.protocol) {
            return Err(ExtractionError::UnsupportedProtocol(
                document.protocol.id.clone(),
            ));
        }
        ensure_project_complete(project)?;
        std::fs::create_dir_all(output).map_err(|err| ExtractionError::Io(err.to_string()))?;

        let mut records = Vec::with_capacity(document.cases.len());
        let sample_rate_hz = document.protocol_config.sample_rate.get();
        for case in &document.cases {
            let state = project
                .state()
                .cases
                .get(&case.id)
                .ok_or_else(|| ExtractionError::Incomplete(case.id.clone()))?;
            let expected_sha = state
                .wav_sha256
                .clone()
                .ok_or_else(|| ExtractionError::Incomplete(case.id.clone()))?;
            let path = project.final_audio_path(&case.id);
            let actual_sha =
                sha256_file(&path).map_err(|err| ExtractionError::Io(err.to_string()))?;
            if actual_sha != expected_sha {
                return Err(ExtractionError::ChecksumMismatch {
                    case_id: case.id.clone(),
                    expected: expected_sha,
                    found: actual_sha,
                });
            }
            let wav = wav_reader::read_mono_float32(&path)?;
            wav_reader::require_sample_rate(&wav, sample_rate_hz)?;
            if let Some(frames) = state.exact_frames {
                wav_reader::require_frame_count(&wav, frames)?;
            }
            records.push(analyse_case(project, case, &wav.samples, actual_sha)?);
        }

        let fits = build_fits(&records);
        let fingerprint = extractor_fingerprint();
        let artifact = TierAArtifact {
            schema_id: "synth-capture-tier-a-derived-v1".to_string(),
            extractor_id: TIER_A_EXTRACTOR_ID.to_string(),
            extractor_revision: TIER_A_EXTRACTOR_REVISION,
            extractor_fingerprint: fingerprint.clone(),
            project_id: document.project_id.clone(),
            target_id: document.target.id.clone(),
            target_revision: document.target.revision.clone(),
            adapter_revision: document.target.adapter_revision.clone(),
            mapping_fingerprint: document.target.mapping_fingerprint.clone(),
            protocol_id: document.protocol.id.clone(),
            protocol_revision: document.protocol.revision.clone(),
            scientific_fingerprint: document.scientific_fingerprint.clone(),
            sample_rate_hz,
            stimulus_output: document.stimulus_output.clone(),
            method: analysis_method(&document.protocol.id).to_string(),
            records,
            fits,
        };
        let path = output.join(format!("{}-summary-v1.json", document.protocol.id));
        let bytes = serde_json::to_vec_pretty(&artifact)
            .map_err(|err| ExtractionError::Io(err.to_string()))?;
        std::fs::write(&path, [bytes.as_slice(), b"\n"].concat())
            .map_err(|err| ExtractionError::Io(err.to_string()))?;

        Ok(ExtractionSummary {
            project_id: document.project_id.clone(),
            output_dir: output.to_path_buf(),
            waveform_count: 0,
            note_count: artifact.records.len(),
            files: vec![path],
            extractor_fingerprint: fingerprint,
            scientific_fingerprint: document.scientific_fingerprint.clone(),
        })
    }
}

fn analyse_case(
    project: &CaptureProject,
    case: &CaptureCase,
    samples: &[f32],
    wav_sha256: String,
) -> Result<MeasurementRecord, ExtractionError> {
    let protocol_id = project.document().protocol.id.as_str();
    let sample_rate = f64::from(project.document().protocol_config.sample_rate.get());
    let (control_kind, control_normalized, native_raw) = control_value(project, case);
    let mut measured_frequency_hz = None;
    let mut duty_cycle = None;
    let mut q = None;
    let mut envelope_time_seconds = None;
    let mut envelope_level_rms = None;
    let mut lfo_rate_hz = None;
    let mut latency_frames = None;
    let mut transfer = Vec::new();
    let mut stimulus = None;

    match protocol_id {
        CONTROL_LAW_PITCH_V1_ID | OSCILLATOR_PWM_STATIC_V1_ID => {
            let expected = case.expected_fundamental_hz.map(|value| value.get());
            let pitch =
                extract_pitch(samples, sample_rate, 1024, 64, 512, expected).map_err(|err| {
                    ExtractionError::Case {
                        case_id: case.id.clone(),
                        message: err.to_string(),
                    }
                })?;
            measured_frequency_hz = Some(pitch.frequency_hz);
            duty_cycle =
                (protocol_id == OSCILLATOR_PWM_STATIC_V1_ID).then_some(pitch.duty_above_midpoint);
        }
        CONTROL_LAW_CUTOFF_V1_ID | CONTROL_LAW_RESONANCE_V1_ID => {
            let spectral = spectral_peak_q(samples, sample_rate)?;
            measured_frequency_hz = Some(spectral.0);
            q = Some(spectral.1);
        }
        AMP_ENV_SHAPE_V1_ID | FILTER_ENV_SHAPE_V1_ID => {
            let envelope = envelope_measurement(
                samples,
                sample_rate,
                &case.id,
                case.note_off_offset.map(|value| value.get()),
            );
            envelope_time_seconds = envelope.time_seconds;
            envelope_level_rms = envelope.level_rms;
        }
        LFO_RATE_LAW_V1_ID => {
            lfo_rate_hz = estimate_pitch_modulation_rate(samples, sample_rate);
        }
        CHAIN_LOOPBACK_V1_ID => {
            if let Some(generated) = chain_stimulus(&case.id, sample_rate as u32, samples.len()) {
                verify_played_stimulus(project, case, &generated.provenance)?;
                let latency =
                    sync_latency_frames(samples, &generated.provenance).ok_or_else(|| {
                        ExtractionError::Case {
                            case_id: case.id.clone(),
                            message: "synchronization marker was not measurable".to_string(),
                        }
                    })?;
                latency_frames = Some(latency as u64);
                if generated.provenance.sweep_frames.is_some() {
                    transfer = deconvolved_transfer_bins(
                        &generated.samples,
                        samples,
                        latency,
                        &generated.provenance,
                    )?;
                }
                stimulus = Some(generated.provenance);
            }
        }
        _ => unreachable!("supports checked above"),
    }

    let rms = (samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len() as f64)
        .sqrt();
    Ok(MeasurementRecord {
        case_id: case.id.clone(),
        series: series_name(&case.id),
        role: format!("{:?}", case.role).to_lowercase(),
        control_kind,
        control_normalized,
        native_raw,
        measured_frequency_hz,
        duty_cycle,
        q,
        envelope_time_seconds,
        envelope_level_rms,
        lfo_rate_hz,
        latency_frames,
        rms,
        transfer,
        stimulus,
        wav_sha256,
    })
}

fn verify_played_stimulus(
    project: &CaptureProject,
    case: &CaptureCase,
    expected: &StimulusProvenance,
) -> Result<(), ExtractionError> {
    let bytes = std::fs::read(project.case_metadata_path(&case.id))
        .map_err(|err| ExtractionError::Io(err.to_string()))?;
    let metadata: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|err| ExtractionError::Io(err.to_string()))?;
    let played: StimulusProvenance =
        serde_json::from_value(metadata.get("stimulus").cloned().ok_or_else(|| {
            ExtractionError::Case {
                case_id: case.id.clone(),
                message: "capture metadata has no played-stimulus provenance".to_string(),
            }
        })?)
        .map_err(|err| ExtractionError::Case {
            case_id: case.id.clone(),
            message: format!("invalid played-stimulus provenance: {err}"),
        })?;
    if &played != expected {
        return Err(ExtractionError::Case {
            case_id: case.id.clone(),
            message: format!(
                "played stimulus does not match extractor reference (expected {}, found {})",
                expected.sha256_f32le, played.sha256_f32le
            ),
        });
    }
    Ok(())
}

fn control_value(
    project: &CaptureProject,
    case: &CaptureCase,
) -> (String, Option<f64>, Option<u16>) {
    let protocol = project.document().protocol.id.as_str();
    let selected = case
        .settings
        .iter()
        .find_map(|setting| match (protocol, setting) {
            (
                OSCILLATOR_PWM_STATIC_V1_ID,
                ParameterSetting::OscillatorPulseWidth { normalized, .. },
            ) => Some(("pulse_width", f64::from(normalized.get()), setting)),
            (
                CONTROL_LAW_PITCH_V1_ID,
                ParameterSetting::OscillatorTuneSemitones { semitones, .. },
            ) => Some(("oscillator_coarse", f64::from(*semitones), setting)),
            (CONTROL_LAW_PITCH_V1_ID, ParameterSetting::OscillatorFineTune { normalized, .. }) => {
                Some(("oscillator_fine", f64::from(normalized.get()), setting))
            }
            (CONTROL_LAW_CUTOFF_V1_ID, ParameterSetting::FilterCutoffNormalized(value)) => {
                Some(("filter_cutoff", f64::from(value.get()), setting))
            }
            (CONTROL_LAW_RESONANCE_V1_ID, ParameterSetting::FilterResonance(value)) => {
                Some(("filter_resonance", f64::from(value.get()), setting))
            }
            (LFO_RATE_LAW_V1_ID, ParameterSetting::LfoRate { normalized, .. }) => {
                Some(("lfo_rate", f64::from(normalized.get()), setting))
            }
            (AMP_ENV_SHAPE_V1_ID, ParameterSetting::AmplifierEnvelope(envelope)) => {
                envelope_control(&case.id, envelope).map(|value| ("amp_envelope", value, setting))
            }
            (FILTER_ENV_SHAPE_V1_ID, ParameterSetting::FilterEnvelope(envelope)) => {
                envelope_control(&case.id, envelope)
                    .map(|value| ("filter_envelope", value, setting))
            }
            _ => None,
        });
    if let Some((kind, value, setting)) = selected {
        return (
            kind.to_string(),
            Some(value),
            native_value_for(&project.document().target.id, setting)
                .or_else(|| normalized_to_raw(value)),
        );
    }
    if let Some(note) = case.tags.note {
        return (
            "midi_note".to_string(),
            Some(f64::from(note.get())),
            Some(u16::from(note.get())),
        );
    }
    ("external_stimulus".to_string(), None, None)
}

fn envelope_control(case_id: &str, envelope: &EnvelopeSetting) -> Option<f64> {
    if case_id.contains("/attack/") {
        Some(f64::from(envelope.attack.get()))
    } else if case_id.contains("/decay/") {
        Some(f64::from(envelope.decay.get()))
    } else if case_id.contains("/sustain/") {
        Some(f64::from(envelope.sustain.get()))
    } else if case_id.contains("/release/") {
        Some(f64::from(envelope.release.get()))
    } else {
        None
    }
}

fn normalized_to_raw(value: f64) -> Option<u16> {
    (0.0..=1.0)
        .contains(&value)
        .then_some((value * 127.0).round() as u16)
}

fn spectral_peak_q(samples: &[f32], sample_rate_hz: f64) -> Result<(f64, f64), ExtractionError> {
    let fft_len = samples.len().min(131_072).next_power_of_two() / 2;
    if fft_len < 1024 {
        return Err(ExtractionError::Message(
            "audio too short for spectral estimate".to_string(),
        ));
    }
    let mut bins: Vec<Complex<f64>> = (0..fft_len)
        .map(|index| {
            let window = 0.5
                - 0.5 * (2.0 * std::f64::consts::PI * index as f64 / (fft_len - 1) as f64).cos();
            Complex::new(f64::from(samples[index]) * window, 0.0)
        })
        .collect();
    FftPlanner::<f64>::new()
        .plan_fft_forward(fft_len)
        .process(&mut bins);
    let magnitudes: Vec<f64> = bins[..fft_len / 2].iter().map(|bin| bin.norm()).collect();
    let first = ((20.0 * fft_len as f64 / sample_rate_hz).ceil() as usize).max(1);
    let last =
        ((20_000.0 * fft_len as f64 / sample_rate_hz).floor() as usize).min(magnitudes.len() - 1);
    let peak = (first..=last)
        .max_by(|left, right| {
            magnitudes[*left]
                .partial_cmp(&magnitudes[*right])
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .ok_or_else(|| ExtractionError::Message("no spectral peak".to_string()))?;
    let threshold = magnitudes[peak] / 2.0_f64.sqrt();
    let mut left = peak;
    while left > first && magnitudes[left] > threshold {
        left -= 1;
    }
    let mut right = peak;
    while right < last && magnitudes[right] > threshold {
        right += 1;
    }
    let bin_hz = sample_rate_hz / fft_len as f64;
    let frequency = peak as f64 * bin_hz;
    let bandwidth = ((right.saturating_sub(left)).max(1) as f64) * bin_hz;
    Ok((frequency, frequency / bandwidth))
}

fn envelope_measurement(
    samples: &[f32],
    sample_rate_hz: f64,
    case_id: &str,
    note_off_seconds: Option<f64>,
) -> EnvelopeMeasurement {
    let window = (sample_rate_hz * 0.005).round().max(1.0) as usize;
    let envelope: Vec<f64> = samples
        .chunks(window)
        .map(|chunk| {
            (chunk
                .iter()
                .map(|sample| f64::from(*sample).powi(2))
                .sum::<f64>()
                / chunk.len() as f64)
                .sqrt()
        })
        .collect();
    if envelope.is_empty() {
        return EnvelopeMeasurement::default();
    }
    let seconds_per_bin = window as f64 / sample_rate_hz;
    if case_id.contains("/sustain/") {
        let tail = (envelope.len() / 5).max(1);
        let level = mean(&envelope[envelope.len() - tail..]);
        return EnvelopeMeasurement {
            time_seconds: None,
            level_rms: Some(level),
        };
    }
    if case_id.contains("/release/") {
        let start = (note_off_seconds.unwrap_or(0.0) / seconds_per_bin) as usize;
        let start = start.min(envelope.len().saturating_sub(1));
        let pre_start = start.saturating_sub(4);
        let initial = mean(&envelope[pre_start..=start]);
        let tail = (envelope.len() / 10).max(1);
        let floor = mean(&envelope[envelope.len() - tail..]);
        let threshold = floor + (initial - floor).max(0.0) * 0.1;
        let time = envelope
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, value)| **value <= threshold)
            .map(|(index, _)| (index.saturating_sub(start)) as f64 * seconds_per_bin)
            .unwrap_or(samples.len() as f64 / sample_rate_hz - note_off_seconds.unwrap_or(0.0));
        return EnvelopeMeasurement {
            time_seconds: Some(time),
            level_rms: None,
        };
    }

    let peak_index = envelope
        .iter()
        .enumerate()
        .max_by(|left, right| {
            left.1
                .partial_cmp(right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
        .unwrap_or(0);
    let peak = envelope[peak_index];
    let time = if case_id.contains("/attack/") {
        let baseline = envelope[0];
        let threshold = baseline + (peak - baseline).max(0.0) * 0.9;
        envelope
            .iter()
            .position(|value| *value >= threshold)
            .map(|index| index as f64 * seconds_per_bin)
    } else {
        let tail = (envelope.len() / 10).max(1);
        let plateau = mean(&envelope[envelope.len() - tail..]);
        let threshold = plateau + (peak - plateau).max(0.0) * 0.1;
        envelope
            .iter()
            .enumerate()
            .skip(peak_index)
            .find(|(_, value)| **value <= threshold)
            .map(|(index, _)| (index - peak_index) as f64 * seconds_per_bin)
    }
    .unwrap_or(samples.len() as f64 / sample_rate_hz);
    EnvelopeMeasurement {
        time_seconds: Some(time),
        level_rms: None,
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

fn estimate_pitch_modulation_rate(samples: &[f32], sample_rate_hz: f64) -> Option<f64> {
    let mean = samples.iter().map(|value| f64::from(*value)).sum::<f64>() / samples.len() as f64;
    let crossings: Vec<usize> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| f64::from(pair[0]) <= mean && f64::from(pair[1]) > mean)
        .map(|(index, _)| index)
        .collect();
    if crossings.len() < 64 {
        return None;
    }
    let periods: Vec<f64> = crossings
        .windows(2)
        .map(|pair| (pair[1] - pair[0]) as f64)
        .collect();
    let average = periods.iter().sum::<f64>() / periods.len() as f64;
    let mut fft_len = 1usize;
    while fft_len * 2 <= periods.len() {
        fft_len *= 2;
    }
    if fft_len < 32 {
        return None;
    }
    let mut bins: Vec<Complex<f64>> = periods[..fft_len]
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let window = 0.5
                - 0.5 * (2.0 * std::f64::consts::PI * index as f64 / (fft_len - 1) as f64).cos();
            Complex::new((*value - average) * window, 0.0)
        })
        .collect();
    FftPlanner::<f64>::new()
        .plan_fft_forward(fft_len)
        .process(&mut bins);
    let period_sample_rate = sample_rate_hz / average;
    let first = ((0.02 * fft_len as f64 / period_sample_rate).ceil() as usize).max(1);
    let last = ((period_sample_rate * 0.45 * fft_len as f64 / period_sample_rate) as usize)
        .min(fft_len / 2 - 1);
    (first..=last)
        .max_by(|left, right| {
            bins[*left]
                .norm()
                .partial_cmp(&bins[*right].norm())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|bin| bin as f64 * period_sample_rate / fft_len as f64)
}

fn sync_latency_frames(samples: &[f32], provenance: &StimulusProvenance) -> Option<usize> {
    let end = provenance
        .sweep_start_frame
        .unwrap_or(samples.len())
        .min(samples.len());
    samples
        .get(provenance.sync_frame..end)?
        .iter()
        .enumerate()
        .max_by(|left, right| {
            left.1
                .abs()
                .partial_cmp(&right.1.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(offset, _)| offset)
}

fn deconvolved_transfer_bins(
    reference: &[f32],
    response: &[f32],
    latency_frames: usize,
    provenance: &StimulusProvenance,
) -> Result<Vec<TransferBin>, ExtractionError> {
    let sample_rate_hz = f64::from(provenance.sample_rate_hz);
    let start = provenance.sweep_start_frame.ok_or_else(|| {
        ExtractionError::Message("sweep provenance has no start frame".to_string())
    })?;
    let frames = provenance.sweep_frames.ok_or_else(|| {
        ExtractionError::Message("sweep provenance has no frame count".to_string())
    })?;
    let usable = frames
        .min(reference.len().saturating_sub(start))
        .min(response.len().saturating_sub(start + latency_frames));
    if usable < 1024 {
        return Err(ExtractionError::Message(
            "aligned sweep response is too short for deconvolution".to_string(),
        ));
    }
    let fft_len = (usable * 2).next_power_of_two();
    let mut reference_bins = vec![Complex::new(0.0, 0.0); fft_len];
    let mut response_bins = vec![Complex::new(0.0, 0.0); fft_len];
    for index in 0..usable {
        reference_bins[index].re = f64::from(reference[start + index]);
        response_bins[index].re = f64::from(response[start + latency_frames + index]);
    }
    let fft = FftPlanner::<f64>::new().plan_fft_forward(fft_len);
    fft.process(&mut reference_bins);
    fft.process(&mut response_bins);
    Ok([
        20.0, 50.0, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0, 20_000.0, 40_000.0,
    ]
    .into_iter()
    .filter(|frequency| *frequency < sample_rate_hz * 0.5)
    .map(|frequency| {
        let index = ((frequency * fft_len as f64 / sample_rate_hz).round() as usize)
            .min(reference_bins.len() - 1);
        let input = reference_bins[index];
        let denominator = input.norm_sqr().max(1e-30);
        let transfer = response_bins[index] * input.conj() / denominator;
        TransferBin {
            frequency_hz: frequency,
            magnitude_db: 20.0 * transfer.norm().max(1e-15).log10(),
            phase_radians: transfer.arg(),
        }
    })
    .collect())
}

fn build_fits(records: &[MeasurementRecord]) -> Vec<FitSummary> {
    let mut groups: BTreeMap<&str, Vec<&MeasurementRecord>> = BTreeMap::new();
    for record in records {
        groups.entry(&record.series).or_default().push(record);
    }
    groups
        .into_iter()
        .filter_map(|(series, values)| linear_fit(series, &values))
        .collect()
}

fn linear_fit(series: &str, records: &[&MeasurementRecord]) -> Option<FitSummary> {
    let points: Vec<(&str, f64, f64)> = records
        .iter()
        .filter_map(|record| {
            let x = record
                .native_raw
                .map(f64::from)
                .or(record.control_normalized)?;
            let y = record
                .measured_frequency_hz
                .or(record.duty_cycle)
                .or(record.q)
                .or(record.envelope_time_seconds)
                .or(record.envelope_level_rms)
                .or(record.lfo_rate_hz)?;
            Some((record.case_id.as_str(), x, y))
        })
        .collect();
    if points.len() < 2 {
        return None;
    }
    let mean_x = points.iter().map(|point| point.1).sum::<f64>() / points.len() as f64;
    let mean_y = points.iter().map(|point| point.2).sum::<f64>() / points.len() as f64;
    let denominator = points
        .iter()
        .map(|point| (point.1 - mean_x).powi(2))
        .sum::<f64>();
    if denominator <= f64::MIN_POSITIVE {
        return None;
    }
    let slope = points
        .iter()
        .map(|point| (point.1 - mean_x) * (point.2 - mean_y))
        .sum::<f64>()
        / denominator;
    let intercept = mean_y - slope * mean_x;
    let residuals: Vec<Residual> = points
        .iter()
        .map(|point| Residual {
            case_id: point.0.to_string(),
            residual: point.2 - (slope * point.1 + intercept),
        })
        .collect();
    let residual_rms = (residuals
        .iter()
        .map(|item| item.residual.powi(2))
        .sum::<f64>()
        / residuals.len() as f64)
        .sqrt();
    let max_abs_residual = residuals
        .iter()
        .map(|item| item.residual.abs())
        .fold(0.0, f64::max);
    Some(FitSummary {
        series: series.to_string(),
        model: "linear_diagnostic_not_control_law".to_string(),
        slope,
        intercept,
        residual_rms,
        max_abs_residual,
        residuals,
    })
}

fn series_name(case_id: &str) -> String {
    let parts: Vec<&str> = case_id.split('/').collect();
    if parts.len() < 2 {
        return "default".to_string();
    }
    if parts[0] == CONTROL_LAW_RESONANCE_V1_ID && parts.len() >= 3 {
        return parts[1].to_string();
    }
    parts[1].to_string()
}

fn analysis_method(protocol_id: &str) -> &'static str {
    match protocol_id {
        CHAIN_LOOPBACK_V1_ID => {
            "generated sync impulse latency; latency-compensated complex sweep deconvolution"
        }
        CONTROL_LAW_PITCH_V1_ID => "robust phase-landmark period estimate",
        CONTROL_LAW_CUTOFF_V1_ID => "resonant-noise spectral peak",
        CONTROL_LAW_RESONANCE_V1_ID => "resonant-noise -3 dB bandwidth Q",
        OSCILLATOR_PWM_STATIC_V1_ID => "median-cycle midpoint duty",
        AMP_ENV_SHAPE_V1_ID => "5 ms RMS envelope landmarks",
        FILTER_ENV_SHAPE_V1_ID => "5 ms RMS proxy for filter-envelope motion",
        LFO_RATE_LAW_V1_ID => "FFT of carrier period modulation",
        _ => "unknown",
    }
}

fn extractor_fingerprint() -> String {
    let mut hasher = Sha256::new();
    hasher.update(TIER_A_EXTRACTOR_ID.as_bytes());
    hasher.update(TIER_A_EXTRACTOR_REVISION.to_le_bytes());
    hasher.update(SUPPORTED_PROTOCOLS.join("\n").as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Serialize)]
struct TierAArtifact {
    schema_id: String,
    extractor_id: String,
    extractor_revision: u32,
    extractor_fingerprint: String,
    project_id: String,
    target_id: String,
    target_revision: String,
    adapter_revision: String,
    mapping_fingerprint: String,
    protocol_id: String,
    protocol_revision: String,
    scientific_fingerprint: String,
    sample_rate_hz: u32,
    stimulus_output: Option<crate::audio::stimulus::AudioOutputRoute>,
    method: String,
    records: Vec<MeasurementRecord>,
    fits: Vec<FitSummary>,
}

#[derive(Serialize)]
struct MeasurementRecord {
    case_id: String,
    series: String,
    role: String,
    control_kind: String,
    control_normalized: Option<f64>,
    native_raw: Option<u16>,
    measured_frequency_hz: Option<f64>,
    duty_cycle: Option<f64>,
    q: Option<f64>,
    envelope_time_seconds: Option<f64>,
    envelope_level_rms: Option<f64>,
    lfo_rate_hz: Option<f64>,
    latency_frames: Option<u64>,
    rms: f64,
    transfer: Vec<TransferBin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stimulus: Option<StimulusProvenance>,
    wav_sha256: String,
}

#[derive(Serialize)]
struct TransferBin {
    frequency_hz: f64,
    magnitude_db: f64,
    phase_radians: f64,
}

#[derive(Serialize)]
struct FitSummary {
    series: String,
    model: String,
    slope: f64,
    intercept: f64,
    residual_rms: f64,
    max_abs_residual: f64,
    residuals: Vec<Residual>,
}

#[derive(Serialize)]
struct Residual {
    case_id: String,
    residual: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct EnvelopeMeasurement {
    time_seconds: Option<f64>,
    level_rms: Option<f64>,
}

#[cfg(test)]
mod tests {
    use crate::{
        audio::stimulus::chain_stimulus,
        extraction::tier_a_v1::{
            deconvolved_transfer_bins, envelope_measurement, spectral_peak_q, sync_latency_frames,
        },
    };

    #[test]
    fn estimates_resonant_sine_peak() {
        let sample_rate = 48_000.0;
        let samples: Vec<f32> = (0..48_000)
            .map(|index| {
                (2.0 * std::f64::consts::PI * 1_000.0 * index as f64 / sample_rate).sin() as f32
            })
            .collect();
        let (frequency, q) = spectral_peak_q(&samples, sample_rate).unwrap();
        assert!((frequency - 1_000.0).abs() < 2.0);
        assert!(q > 10.0);
    }

    #[test]
    fn finds_attack_landmark() {
        let sample_rate = 1_000.0;
        let samples: Vec<f32> = (0..1_000).map(|index| index as f32 / 999.0).collect();
        let measurement = envelope_measurement(
            &samples,
            sample_rate,
            "amp-env-shape-v1/attack/raw-100",
            None,
        );
        assert!((0.85..=0.95).contains(&measurement.time_seconds.unwrap()));
        assert!(measurement.level_rms.is_none());
    }

    #[test]
    fn sustain_reports_level_instead_of_time() {
        let samples = vec![0.25; 1_000];
        let measurement =
            envelope_measurement(&samples, 1_000.0, "amp-env-shape-v1/sustain/raw-032", None);
        assert!(measurement.time_seconds.is_none());
        assert!((measurement.level_rms.unwrap() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn sweep_deconvolution_recovers_gain_phase_and_latency() {
        let generated =
            chain_stimulus("chain-loopback-v1/log-sweep-20hz-40khz-10s", 4_800, 57_600).unwrap();
        let latency = 37;
        let gain = 0.5_f32;
        let mut response = vec![0.0; generated.samples.len()];
        for (index, sample) in generated.samples.iter().enumerate() {
            if index + latency < response.len() {
                response[index + latency] = *sample * gain;
            }
        }
        let measured_latency = sync_latency_frames(&response, &generated.provenance).unwrap();
        assert_eq!(measured_latency, latency);
        let bins = deconvolved_transfer_bins(
            &generated.samples,
            &response,
            measured_latency,
            &generated.provenance,
        )
        .unwrap();
        assert!(!bins.is_empty());
        for bin in bins {
            assert!((bin.magnitude_db + 6.020_599_913).abs() < 1e-6);
            assert!(bin.phase_radians.abs() < 1e-6);
        }
    }
}
