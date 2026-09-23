use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    domain::{CaptureCase, FrequencyHz, ParameterSetting},
    extraction::{
        CaptureExtractor, ExtractionError, ExtractionSummary, ExtractorDescriptor, analysis,
        ensure_project_complete, estimate_frequency, extract_pitch, wav_reader,
    },
    project::{CaptureProject, sha256_file},
    protocols::{
        ProtocolDescriptor, amp_env_shape_v1::AMP_ENV_SHAPE_V1_ID,
        chain_loopback_v1::CHAIN_LOOPBACK_V1_ID, control_law_cutoff_v1::CONTROL_LAW_CUTOFF_V1_ID,
        control_law_pitch_v1::CONTROL_LAW_PITCH_V1_ID,
        control_law_resonance_v1::CONTROL_LAW_RESONANCE_V1_ID,
        drift_longform_v1::DRIFT_LONGFORM_V1_ID, drive_level_v1::DRIVE_LEVEL_V1_ID,
        filter_env_shape_v1::FILTER_ENV_SHAPE_V1_ID, filter_frf_v1::FILTER_FRF_V1_ID,
        level_nonlinearity_v1::LEVEL_NONLINEARITY_V1_ID, lfo_rate_law_v1::LFO_RATE_LAW_V1_ID,
        oscillator_pwm_static_v1::OSCILLATOR_PWM_STATIC_V1_ID,
        voice_variation_v1::VOICE_VARIATION_V1_ID,
    },
};

pub const EXTRACTOR_REVISION: u32 = 1;
pub const SUPPORTED_PROTOCOL_IDS: [&str; 13] = [
    CHAIN_LOOPBACK_V1_ID,
    CONTROL_LAW_PITCH_V1_ID,
    CONTROL_LAW_CUTOFF_V1_ID,
    CONTROL_LAW_RESONANCE_V1_ID,
    OSCILLATOR_PWM_STATIC_V1_ID,
    FILTER_FRF_V1_ID,
    AMP_ENV_SHAPE_V1_ID,
    FILTER_ENV_SHAPE_V1_ID,
    LFO_RATE_LAW_V1_ID,
    DRIVE_LEVEL_V1_ID,
    DRIFT_LONGFORM_V1_ID,
    LEVEL_NONLINEARITY_V1_ID,
    VOICE_VARIATION_V1_ID,
];

const SPECTRUM_FRAMES: usize = 8_192;
const TRAJECTORY_WINDOW_FRAMES: usize = 4_096;
const TRAJECTORY_HOP_FRAMES: usize = 1_024;

#[derive(Clone, Debug)]
pub struct ProtocolSuiteExtractorV1 {
    protocol_id: String,
}

impl ProtocolSuiteExtractorV1 {
    pub fn for_protocol(protocol_id: &str) -> Option<Self> {
        SUPPORTED_PROTOCOL_IDS.contains(&protocol_id).then(|| Self {
            protocol_id: protocol_id.to_string(),
        })
    }
}

impl CaptureExtractor for ProtocolSuiteExtractorV1 {
    fn descriptor(&self) -> ExtractorDescriptor {
        ExtractorDescriptor {
            id: self.protocol_id.clone(),
            revision: EXTRACTOR_REVISION.to_string(),
        }
    }

    fn supports(&self, protocol: &ProtocolDescriptor) -> bool {
        protocol.id == self.protocol_id && SUPPORTED_PROTOCOL_IDS.contains(&protocol.id.as_str())
    }

    fn extract(
        &self,
        project: &CaptureProject,
        output: &Path,
    ) -> Result<ExtractionSummary, ExtractionError> {
        if !self.supports(&project.document().protocol) {
            return Err(ExtractionError::UnsupportedProtocol(
                project.document().protocol.id.clone(),
            ));
        }
        ensure_project_complete(project)?;
        std::fs::create_dir_all(output).map_err(|err| ExtractionError::Io(err.to_string()))?;

        let sample_rate_hz = project.document().protocol_config.sample_rate.get();
        let loaded = project
            .document()
            .cases
            .iter()
            .map(|case| load_case(project, case, sample_rate_hz))
            .collect::<Result<Vec<_>, _>>()?;
        let silence_rms = loaded
            .iter()
            .find(|loaded| loaded.case.kind == crate::domain::CaseKind::Silence)
            .map(|loaded| analysis::rms_f64(&loaded.samples))
            .unwrap_or(1e-6);
        let reference_spectrum = loaded
            .iter()
            .find(|loaded| loaded.case.id.ends_with("/reference"))
            .and_then(|loaded| {
                analysis::welch_power_spectrum(
                    &loaded.samples,
                    f64::from(sample_rate_hz),
                    SPECTRUM_FRAMES,
                    0.5,
                )
            });

        let cases = loaded
            .iter()
            .map(|loaded| {
                summarize_case(
                    &self.protocol_id,
                    loaded,
                    sample_rate_hz,
                    silence_rms,
                    reference_spectrum.as_ref(),
                )
            })
            .collect::<Vec<_>>();
        let aggregate = aggregate_metrics(&self.protocol_id, &cases);
        let fingerprint = extractor_fingerprint(&self.protocol_id);
        let summary = SuiteSummary {
            schema_id: "synth-capture-protocol-extraction-v1",
            extractor_revision: EXTRACTOR_REVISION,
            extractor_fingerprint: fingerprint.clone(),
            provenance: analysis::provenance(project.document(), sample_rate_hz),
            method: method_for(&self.protocol_id),
            limitations: limitations_for(&self.protocol_id),
            cases,
            aggregate,
        };
        let path = output.join(format!("{}-summary-v1.json", self.protocol_id));
        let text = serde_json::to_string_pretty(&summary)
            .map_err(|err| ExtractionError::Io(err.to_string()))?
            + "\n";
        std::fs::write(&path, text).map_err(|err| ExtractionError::Io(err.to_string()))?;

        Ok(ExtractionSummary {
            project_id: project.document().project_id.clone(),
            output_dir: output.to_path_buf(),
            waveform_count: usize::from(!loaded.is_empty()),
            note_count: loaded.len(),
            files: vec![path],
            extractor_fingerprint: fingerprint,
            scientific_fingerprint: project.document().scientific_fingerprint.clone(),
        })
    }
}

struct LoadedCase<'a> {
    case: &'a CaptureCase,
    samples: Vec<f32>,
    wav_sha256: String,
}

#[derive(Serialize)]
struct SuiteSummary {
    schema_id: &'static str,
    extractor_revision: u32,
    extractor_fingerprint: String,
    provenance: analysis::ExtractionProvenance,
    method: &'static str,
    limitations: Vec<&'static str>,
    cases: Vec<CaseSummary>,
    aggregate: Value,
}

#[derive(Serialize)]
struct CaseSummary {
    case_id: String,
    wav_sha256: String,
    midi_note: Option<u8>,
    settings: Vec<ParameterSetting>,
    rms_dbfs: Option<f64>,
    peak: f64,
    dc: f64,
    analysis: Value,
}

fn load_case<'a>(
    project: &CaptureProject,
    case: &'a CaptureCase,
    sample_rate_hz: u32,
) -> Result<LoadedCase<'a>, ExtractionError> {
    let entry = project
        .state()
        .cases
        .get(&case.id)
        .ok_or_else(|| ExtractionError::Incomplete(case.id.clone()))?;
    let path = project.final_audio_path(&case.id);
    let wav = wav_reader::read_mono_float32(&path)?;
    wav_reader::require_sample_rate(&wav, sample_rate_hz)?;
    if let Some(frames) = entry.exact_frames {
        wav_reader::require_frame_count(&wav, frames)?;
    }
    let expected = entry
        .wav_sha256
        .clone()
        .ok_or_else(|| ExtractionError::Incomplete(case.id.clone()))?;
    let found = sha256_file(&path).map_err(|err| ExtractionError::Io(err.to_string()))?;
    if found != expected {
        return Err(ExtractionError::ChecksumMismatch {
            case_id: case.id.clone(),
            expected,
            found,
        });
    }
    Ok(LoadedCase {
        case,
        samples: wav.samples,
        wav_sha256: found,
    })
}

fn summarize_case(
    protocol_id: &str,
    loaded: &LoadedCase<'_>,
    sample_rate_hz: u32,
    silence_rms: f64,
    reference_spectrum: Option<&analysis::WelchSpectrum>,
) -> CaseSummary {
    let samples = &loaded.samples;
    let rms = analysis::rms_f64(samples);
    let rms_dbfs = finite((rms > 0.0).then(|| 20.0 * rms.log10()));
    let peak = samples
        .iter()
        .map(|sample| f64::from(sample.abs()))
        .fold(0.0, f64::max);
    let dc = if samples.is_empty() {
        0.0
    } else {
        samples.iter().map(|sample| f64::from(*sample)).sum::<f64>() / samples.len() as f64
    };
    let specific = match protocol_id {
        CHAIN_LOOPBACK_V1_ID => chain_metrics(samples, sample_rate_hz, silence_rms),
        CONTROL_LAW_PITCH_V1_ID => pitch_metrics(loaded.case, samples, sample_rate_hz),
        CONTROL_LAW_CUTOFF_V1_ID | CONTROL_LAW_RESONANCE_V1_ID => {
            resonance_metrics(samples, sample_rate_hz)
        }
        OSCILLATOR_PWM_STATIC_V1_ID => pwm_metrics(loaded.case, samples, sample_rate_hz),
        FILTER_FRF_V1_ID => frf_metrics(samples, sample_rate_hz, reference_spectrum),
        AMP_ENV_SHAPE_V1_ID => envelope_metrics(loaded.case, samples, sample_rate_hz),
        FILTER_ENV_SHAPE_V1_ID => filter_envelope_metrics(samples, sample_rate_hz),
        LFO_RATE_LAW_V1_ID => modulation_metrics(loaded.case, samples, sample_rate_hz),
        DRIVE_LEVEL_V1_ID | LEVEL_NONLINEARITY_V1_ID => {
            harmonic_metrics(loaded.case, samples, sample_rate_hz)
        }
        DRIFT_LONGFORM_V1_ID | VOICE_VARIATION_V1_ID => {
            drift_metrics(loaded.case, samples, sample_rate_hz)
        }
        _ => Value::Null,
    };
    CaseSummary {
        case_id: loaded.case.id.clone(),
        wav_sha256: loaded.wav_sha256.clone(),
        midi_note: loaded
            .case
            .stimulus
            .as_ref()
            .map(|stimulus| stimulus.note.get()),
        settings: loaded.case.settings.clone(),
        rms_dbfs,
        peak,
        dc,
        analysis: specific,
    }
}

fn aggregate_metrics(protocol_id: &str, cases: &[CaseSummary]) -> Value {
    match protocol_id {
        CONTROL_LAW_PITCH_V1_ID => pitch_fit(cases),
        CONTROL_LAW_CUTOFF_V1_ID => cutoff_fit(cases),
        CONTROL_LAW_RESONANCE_V1_ID => resonance_onset(cases),
        VOICE_VARIATION_V1_ID => voice_variation_summary(cases),
        _ => Value::Null,
    }
}

fn voice_variation_summary(cases: &[CaseSummary]) -> Value {
    let frequencies = cases
        .iter()
        .filter_map(|case| case.analysis["mean_frequency_hz"].as_f64())
        .collect::<Vec<_>>();
    let mean = analysis::mean_f64(&frequencies);
    let cents = frequencies
        .iter()
        .filter(|frequency| **frequency > 0.0 && mean > 0.0)
        .map(|frequency| 1200.0 * (frequency / mean).log2())
        .collect::<Vec<_>>();
    let residual_for_period = |period: usize| {
        if cents.len() < period * 2 {
            return None;
        }
        let means = (0..period)
            .map(|slot| {
                analysis::mean_f64(
                    &cents
                        .iter()
                        .skip(slot)
                        .step_by(period)
                        .copied()
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        let residuals = cents
            .iter()
            .enumerate()
            .map(|(index, value)| value - means[index % period])
            .collect::<Vec<_>>();
        Some(analysis::std_f64(&residuals))
    };
    let residual_8 = residual_for_period(8);
    let residual_16 = residual_for_period(16);
    let inferred = match (residual_8, residual_16) {
        (Some(eight), Some(sixteen)) if eight < sixteen * 0.8 => Some(8),
        (Some(eight), Some(sixteen)) if sixteen < eight * 0.8 => Some(16),
        _ => None,
    };
    json!({
        "case_count": cases.len(),
        "frequency_observations": frequencies.len(),
        "aggregate_std_cents": finite((!cents.is_empty()).then(|| analysis::std_f64(&cents))),
        "period_8_residual_std_cents": finite(residual_8),
        "period_16_residual_std_cents": finite(residual_16),
        "inferred_voice_period": inferred,
        "voice_identity_assigned": inferred.is_some(),
    })
}

fn pitch_fit(cases: &[CaseSummary]) -> Value {
    let points = cases
        .iter()
        .filter(|case| {
            !case
                .settings
                .iter()
                .any(|setting| matches!(setting, ParameterSetting::OscillatorFineTune { .. }))
        })
        .filter_map(|case| {
            let note = f64::from(case.midi_note?);
            let frequency = case.analysis["measured_frequency_hz"].as_f64()?;
            Some((note, 69.0 + 12.0 * (frequency / 440.0).log2()))
        })
        .collect::<Vec<_>>();
    let xs = points.iter().map(|point| point.0).collect::<Vec<_>>();
    let ys = points.iter().map(|point| point.1).collect::<Vec<_>>();
    let fit = analysis::linear_fit(&xs, &ys);
    let fine_points = cases
        .iter()
        .filter_map(|case| {
            let normalized = case.settings.iter().find_map(|setting| match setting {
                ParameterSetting::OscillatorFineTune { normalized, .. } => {
                    Some(f64::from(normalized.get()))
                }
                _ => None,
            })?;
            let note = case.midi_note?;
            let expected = crate::domain::MidiNote::try_new(note)
                .ok()?
                .frequency_hz()
                .get();
            let measured = case.analysis["measured_frequency_hz"].as_f64()?;
            Some((normalized, 1200.0 * (measured / expected).log2()))
        })
        .collect::<Vec<_>>();
    let fine_xs = fine_points.iter().map(|point| point.0).collect::<Vec<_>>();
    let fine_ys = fine_points.iter().map(|point| point.1).collect::<Vec<_>>();
    let fine_fit = analysis::linear_fit(&fine_xs, &fine_ys);
    json!({
        "midi_note_fit": fit.map(|(slope, intercept, residual_semitones)| json!({
            "semitones_per_midi_note": slope,
            "intercept_semitones": intercept,
            "residual_rms_cents": residual_semitones * 100.0,
            "points": points.len(),
        })),
        "fine_tune_fit": fine_fit.map(|(slope, intercept, residual_cents)| json!({
            "cents_per_normalized_unit": slope,
            "center_offset_cents": intercept,
            "residual_rms_cents": residual_cents,
            "points": fine_points.len(),
        })),
    })
}

fn cutoff_fit(cases: &[CaseSummary]) -> Value {
    let points = cases
        .iter()
        .filter_map(|case| {
            let normalized = case.settings.iter().find_map(|setting| match setting {
                ParameterSetting::FilterCutoffNormalized(value) => Some(f64::from(value.get())),
                _ => None,
            })?;
            let frequency = case.analysis["frequency_hz"].as_f64()?;
            (frequency > 0.0).then_some((normalized, frequency.log2()))
        })
        .collect::<Vec<_>>();
    let xs = points.iter().map(|point| point.0).collect::<Vec<_>>();
    let ys = points.iter().map(|point| point.1).collect::<Vec<_>>();
    let fit = analysis::linear_fit(&xs, &ys);
    json!({
        "log2_frequency_fit": fit.map(|(slope, intercept, residual_octaves)| json!({
            "octaves_per_normalized_unit": slope,
            "intercept_log2_hz": intercept,
            "residual_rms_cents": residual_octaves * 1200.0,
            "points": points.len(),
        })),
    })
}

fn resonance_onset(cases: &[CaseSummary]) -> Value {
    let onset = cases.iter().find_map(|case| {
        let self_oscillating = case.analysis["self_oscillating"].as_bool()?;
        if !self_oscillating {
            return None;
        }
        case.settings.iter().find_map(|setting| match setting {
            ParameterSetting::FilterResonance(value) => Some(value.get()),
            _ => None,
        })
    });
    json!({ "self_oscillation_onset_normalized": onset })
}

fn chain_metrics(samples: &[f32], sample_rate_hz: u32, silence_rms: f64) -> Value {
    json!({
        "onset_latency_secs": finite(analysis::onset_latency_secs(
            samples,
            f64::from(sample_rate_hz),
            silence_rms,
        )),
        "spectral_landmarks": spectral_landmarks(samples, sample_rate_hz),
    })
}

fn pitch_metrics(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let expected = case.expected_fundamental_hz.map(FrequencyHz::get);
    let measured = estimate_frequency(samples, f64::from(sample_rate_hz), expected).ok();
    let cents = measured
        .zip(expected)
        .map(|(measured, expected)| 1200.0 * (measured / expected).log2());
    json!({
        "expected_frequency_hz": expected,
        "measured_frequency_hz": finite(measured),
        "pitch_error_cents": finite(cents),
    })
}

fn resonance_metrics(samples: &[f32], sample_rate_hz: u32) -> Value {
    let landmarks = spectral_landmarks(samples, sample_rate_hz);
    json!({
        "method": "self_oscillation_spectrum",
        "frequency_hz": landmarks.dominant_frequency_hz,
        "q": landmarks.q,
        "self_oscillating": landmarks.dominant_frequency_hz.is_some(),
    })
}

fn pwm_metrics(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let expected = case.expected_fundamental_hz.map(FrequencyHz::get);
    let extracted = extract_pitch(samples, f64::from(sample_rate_hz), 2048, 64, 512, expected).ok();
    json!({
        "requested_duty": case.tags.pulse_width.map(|width| width.get()),
        "measured_frequency_hz": extracted.as_ref().map(|value| value.frequency_hz),
        "duty_above_midpoint": extracted.as_ref().map(|value| value.duty_above_midpoint),
        "period_jitter_ppm": extracted.as_ref().map(|value| value.period_jitter_ppm),
        "median_cycle": extracted.map(|value| value.median_cycle_normalized),
    })
}

fn frf_metrics(
    samples: &[f32],
    sample_rate_hz: u32,
    reference: Option<&analysis::WelchSpectrum>,
) -> Value {
    let spectrum =
        analysis::welch_power_spectrum(samples, f64::from(sample_rate_hz), SPECTRUM_FRAMES, 0.5);
    let transfer = spectrum.as_ref().and_then(|spectrum| {
        reference.map(|reference| {
            spectrum
                .power
                .iter()
                .zip(&reference.power)
                .enumerate()
                .skip(1)
                .step_by(8)
                .take_while(|(bin, _)| *bin as f64 * spectrum.bin_hz <= 20_000.0)
                .map(|(bin, (output, input))| {
                    json!({
                        "frequency_hz": bin as f64 * spectrum.bin_hz,
                        "magnitude_db": finite((*input > 1e-30).then(|| 10.0 * (output / input).log10())),
                    })
                })
                .collect::<Vec<_>>()
        })
    });
    json!({
        "magnitude_response": transfer,
        "phase_response": null,
        "spectral_landmarks": spectral_landmarks(samples, sample_rate_hz),
    })
}

fn envelope_metrics(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let envelope = rms_envelope(samples, sample_rate_hz);
    let peak = envelope.iter().copied().fold(0.0, f64::max);
    let peak_index = envelope
        .iter()
        .position(|value| (*value - peak).abs() < f64::EPSILON);
    let t10 = first_crossing(&envelope, peak * 0.1);
    let t90 = first_crossing(&envelope, peak * 0.9);
    let block_secs = envelope_block_frames(sample_rate_hz) as f64 / f64::from(sample_rate_hz);
    let release_start = (case.capture.get() / block_secs).round() as usize;
    let held = &envelope[..release_start.min(envelope.len())];
    let release = envelope.get(release_start..).unwrap_or_default();
    let release_initial = release.first().copied().unwrap_or(0.0);
    let release_90 = release
        .iter()
        .position(|value| *value <= release_initial * 0.9);
    let release_10 = release
        .iter()
        .position(|value| *value <= release_initial * 0.1);
    json!({
        "peak_envelope": peak,
        "peak_time_secs": peak_index.map(|index| index as f64 * block_secs),
        "attack_10_to_90_secs": t10.zip(t90).map(|(a, b)| (b.saturating_sub(a)) as f64 * block_secs),
        "sustain_rms": finite(tail_mean(held)),
        "release_90_to_10_secs": release_90.zip(release_10)
            .map(|(a, b)| (b.saturating_sub(a)) as f64 * block_secs),
    })
}

fn filter_envelope_metrics(samples: &[f32], sample_rate_hz: u32) -> Value {
    let trajectory = trajectory(samples, sample_rate_hz, None);
    let start = trajectory.first().map(|point| point.frequency_hz);
    let peak = trajectory
        .iter()
        .map(|point| point.frequency_hz)
        .reduce(f64::max);
    let end = trajectory.last().map(|point| point.frequency_hz);
    json!({
        "start_frequency_hz": finite(start),
        "peak_frequency_hz": finite(peak),
        "end_frequency_hz": finite(end),
        "trajectory": trajectory.iter().step_by(4).map(|point| json!({
            "time_secs": point.time_secs,
            "frequency_hz": point.frequency_hz,
        })).collect::<Vec<_>>(),
    })
}

fn modulation_metrics(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let expected = case.expected_fundamental_hz.map(FrequencyHz::get);
    let trajectory = trajectory(samples, sample_rate_hz, expected);
    let values = trajectory
        .iter()
        .map(|point| point.frequency_hz)
        .collect::<Vec<_>>();
    let sample_period = f64::from(TRAJECTORY_HOP_FRAMES as u32) / f64::from(sample_rate_hz);
    json!({
        "rate_hz": finite(estimate_series_rate(&values, sample_period)),
        "frequency_min_hz": finite(values.iter().copied().reduce(f64::min)),
        "frequency_max_hz": finite(values.iter().copied().reduce(f64::max)),
    })
}

fn harmonic_metrics(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let expected = case.expected_fundamental_hz.map(FrequencyHz::get);
    let extracted = extract_pitch(samples, f64::from(sample_rate_hz), 2048, 16, 512, expected).ok();
    let ratios = extracted.as_ref().and_then(|value| {
        let fundamental = value.complex_harmonics.get(1)?.norm();
        Some(
            value
                .complex_harmonics
                .iter()
                .enumerate()
                .skip(2)
                .map(|(harmonic, value)| {
                    let ratio = if fundamental > 0.0 {
                        f64::from(value.norm() / fundamental)
                    } else {
                        0.0
                    };
                    json!({
                        "harmonic": harmonic,
                        "relative_db": finite((ratio > 0.0).then(|| 20.0 * ratio.log10())),
                    })
                })
                .collect::<Vec<_>>(),
        )
    });
    json!({
        "measured_frequency_hz": extracted.as_ref().map(|value| value.frequency_hz),
        "crest_factor": extracted.as_ref().map(|value| value.crest_factor),
        "harmonic_ratios": ratios,
    })
}

fn drift_metrics(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let expected = case.expected_fundamental_hz.map(FrequencyHz::get);
    let trajectory = trajectory(samples, sample_rate_hz, expected);
    let frequencies = trajectory
        .iter()
        .map(|point| point.frequency_hz)
        .collect::<Vec<_>>();
    let mean = analysis::mean_f64(&frequencies);
    let cents = frequencies
        .iter()
        .filter(|frequency| **frequency > 0.0 && mean > 0.0)
        .map(|frequency| 1200.0 * (frequency / mean).log2())
        .collect::<Vec<_>>();
    json!({
        "mean_frequency_hz": finite((mean > 0.0).then_some(mean)),
        "frequency_std_hz": finite((!frequencies.is_empty()).then(|| analysis::std_f64(&frequencies))),
        "drift_std_cents": finite((!cents.is_empty()).then(|| analysis::std_f64(&cents))),
        "lag_1_autocorrelation": finite((cents.len() > 2).then(|| analysis::autocorrelation(&cents, 1))),
        "trajectory_points": trajectory.len(),
    })
}

#[derive(Serialize)]
struct SpectralLandmarks {
    dominant_frequency_hz: Option<f64>,
    bandwidth_3db_hz: Option<f64>,
    q: Option<f64>,
}

fn spectral_landmarks(samples: &[f32], sample_rate_hz: u32) -> SpectralLandmarks {
    let Some(spectrum) =
        analysis::welch_power_spectrum(samples, f64::from(sample_rate_hz), SPECTRUM_FRAMES, 0.5)
    else {
        return SpectralLandmarks {
            dominant_frequency_hz: None,
            bandwidth_3db_hz: None,
            q: None,
        };
    };
    let Some((peak_bin, peak_power)) = spectrum
        .power
        .iter()
        .enumerate()
        .skip(1)
        .max_by(|left, right| left.1.total_cmp(right.1))
    else {
        return SpectralLandmarks {
            dominant_frequency_hz: None,
            bandwidth_3db_hz: None,
            q: None,
        };
    };
    if *peak_power <= 1e-20 {
        return SpectralLandmarks {
            dominant_frequency_hz: None,
            bandwidth_3db_hz: None,
            q: None,
        };
    }
    let half_power = peak_power * 0.5;
    let lower = (1..=peak_bin)
        .rev()
        .find(|bin| spectrum.power[*bin] < half_power)
        .unwrap_or(1);
    let upper = (peak_bin..spectrum.power.len())
        .find(|bin| spectrum.power[*bin] < half_power)
        .unwrap_or(spectrum.power.len() - 1);
    let frequency = peak_bin as f64 * spectrum.bin_hz;
    let bandwidth = (upper.saturating_sub(lower)) as f64 * spectrum.bin_hz;
    SpectralLandmarks {
        dominant_frequency_hz: finite(Some(frequency)),
        bandwidth_3db_hz: finite((bandwidth > 0.0).then_some(bandwidth)),
        q: finite((bandwidth > 0.0).then(|| frequency / bandwidth)),
    }
}

fn trajectory(
    samples: &[f32],
    sample_rate_hz: u32,
    expected_frequency: Option<f64>,
) -> Vec<analysis::FrequencyPoint> {
    analysis::frequency_trajectory(
        samples,
        f64::from(sample_rate_hz),
        TRAJECTORY_WINDOW_FRAMES,
        TRAJECTORY_HOP_FRAMES,
        expected_frequency,
        estimate_frequency,
    )
}

fn rms_envelope(samples: &[f32], sample_rate_hz: u32) -> Vec<f64> {
    let block = envelope_block_frames(sample_rate_hz);
    samples
        .chunks(block)
        .filter(|chunk| chunk.len() == block)
        .map(analysis::rms_f64)
        .collect()
}

fn envelope_block_frames(sample_rate_hz: u32) -> usize {
    ((sample_rate_hz as f64 * 0.002).round() as usize).max(16)
}

fn first_crossing(values: &[f64], threshold: f64) -> Option<usize> {
    values.iter().position(|value| *value >= threshold)
}

fn tail_mean(values: &[f64]) -> Option<f64> {
    let start = values.len() * 3 / 4;
    (!values.is_empty()).then(|| analysis::mean_f64(&values[start..]))
}

fn estimate_series_rate(values: &[f64], sample_period_secs: f64) -> Option<f64> {
    if values.len() < 4 || sample_period_secs <= 0.0 {
        return None;
    }
    let mean = analysis::mean_f64(values);
    let crossings = values
        .windows(2)
        .enumerate()
        .filter_map(|(index, pair)| (pair[0] < mean && pair[1] >= mean).then_some(index + 1))
        .collect::<Vec<_>>();
    let periods = crossings
        .windows(2)
        .map(|pair| (pair[1] - pair[0]) as f64 * sample_period_secs)
        .filter(|period| *period > 0.0)
        .collect::<Vec<_>>();
    let mean_period = analysis::mean_f64(&periods);
    (mean_period > 0.0).then(|| 1.0 / mean_period)
}

fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite())
}

fn extractor_fingerprint(protocol_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"synth-capture-protocol-suite-extractor\0");
    hasher.update(protocol_id.as_bytes());
    hasher.update(EXTRACTOR_REVISION.to_le_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn method_for(protocol_id: &str) -> &'static str {
    match protocol_id {
        CHAIN_LOOPBACK_V1_ID => "silence RMS, onset threshold, and Welch spectral landmarks",
        CONTROL_LAW_PITCH_V1_ID => "robust autocorrelation frequency estimate",
        CONTROL_LAW_CUTOFF_V1_ID | CONTROL_LAW_RESONANCE_V1_ID => {
            "self-oscillation Welch peak and -3 dB bandwidth"
        }
        OSCILLATOR_PWM_STATIC_V1_ID => "robust cycle extraction and midpoint duty measurement",
        FILTER_FRF_V1_ID => "Welch output/reference power ratio",
        AMP_ENV_SHAPE_V1_ID => "2 ms block-RMS envelope landmarks",
        FILTER_ENV_SHAPE_V1_ID => "windowed self-oscillation frequency trajectory",
        LFO_RATE_LAW_V1_ID => "windowed pitch trajectory and rising mean crossings",
        DRIVE_LEVEL_V1_ID | LEVEL_NONLINEARITY_V1_ID => {
            "robust median cycle and complex harmonic ratios"
        }
        DRIFT_LONGFORM_V1_ID => "windowed pitch trajectory statistics",
        VOICE_VARIATION_V1_ID => {
            "repeated-note pitch statistics with guarded 8/16-period inference"
        }
        _ => "unknown",
    }
}

fn limitations_for(protocol_id: &str) -> Vec<&'static str> {
    match protocol_id {
        CHAIN_LOOPBACK_V1_ID => vec![
            "The current mono recorder has no generated electrical sweep or simultaneous reference channel; this protocol reports chain health and onset latency, not a calibrated transfer function.",
        ],
        FILTER_FRF_V1_ID => vec![
            "Independent internal-noise takes support a magnitude estimate only. Phase requires a coherent stimulus and simultaneous reference channel and is intentionally null.",
        ],
        CONTROL_LAW_RESONANCE_V1_ID => vec![
            "Below self-oscillation onset the muted-oscillator cases do not provide an excited response, so Q may be absent.",
        ],
        VOICE_VARIATION_V1_ID => vec![
            "Physical voice identities are assigned only when the repeated-note measurements contain a stable 8- or 16-position period; otherwise only aggregate variation is reported.",
        ],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        extraction::protocol_suite_v1::{
            SUPPORTED_PROTOCOL_IDS, envelope_metrics, estimate_series_rate, spectral_landmarks,
        },
        protocols::CaptureProtocol,
    };

    #[test]
    fn registry_has_every_phase_two_protocol_once() {
        let unique = SUPPORTED_PROTOCOL_IDS
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), 13);
    }

    #[test]
    fn spectral_landmarks_find_sine_frequency_and_q() {
        let samples = sine(1_000.0, 96_000.0, 96_000, 0.5);
        let landmarks = spectral_landmarks(&samples, 96_000);
        assert!((landmarks.dominant_frequency_hz.unwrap() - 1_000.0).abs() < 24.0);
        assert!(landmarks.q.unwrap() > 10.0);
    }

    #[test]
    fn modulation_rate_uses_complete_cycles() {
        let values = (0..1_000)
            .map(|index| (2.0 * std::f64::consts::PI * 5.0 * index as f64 / 100.0).sin())
            .collect::<Vec<_>>();
        assert!((estimate_series_rate(&values, 0.01).unwrap() - 5.0).abs() < 0.1);
    }

    #[test]
    fn envelope_metrics_reports_attack() {
        let samples = (0..96_000)
            .map(|index| {
                let amplitude = (index as f64 / 9_600.0).min(1.0);
                (amplitude * (2.0 * std::f64::consts::PI * 440.0 * index as f64 / 96_000.0).sin())
                    as f32
            })
            .collect::<Vec<_>>();
        let case = crate::protocols::amp_env_shape_v1::AmpEnvShapeV1
            .default_config("pro2-v1")
            .and_then(|config| {
                crate::protocols::amp_env_shape_v1::AmpEnvShapeV1.build_cases(&config)
            })
            .unwrap()
            .remove(0);
        let metrics = envelope_metrics(&case, &samples, 96_000);
        let attack = metrics["attack_10_to_90_secs"].as_f64().unwrap();
        assert!((0.06..0.10).contains(&attack));
    }

    fn sine(frequency: f64, sample_rate: f64, frames: usize, amplitude: f64) -> Vec<f32> {
        (0..frames)
            .map(|index| {
                (amplitude
                    * (2.0 * std::f64::consts::PI * frequency * index as f64 / sample_rate).sin())
                    as f32
            })
            .collect()
    }
}
