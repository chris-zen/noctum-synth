use std::path::Path;

use rustfft::{FftPlanner, num_complex::Complex};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    domain::{CaptureCase, FrequencyHz, ParameterSetting},
    extraction::{
        CaptureExtractor, ExtractionError, ExtractionSummary, ExtractorDescriptor, analysis,
        ensure_project_complete, estimate_frequency, extract_pitch, oscillation_line, wav_reader,
    },
    project::{CaptureProject, sha256_file},
    protocols::{
        ProtocolDescriptor, amp_env_shape_v1::AMP_ENV_SHAPE_V1_ID,
        chain_loopback_v1::CHAIN_LOOPBACK_V1_ID, control_law_cutoff_v1::CONTROL_LAW_CUTOFF_V1_ID,
        control_law_pitch_v1::CONTROL_LAW_PITCH_V1_ID,
        control_law_resonance_v1::CONTROL_LAW_RESONANCE_V1_ID,
        drift_longform_v1::DRIFT_LONGFORM_V1_ID, drive_level_v1::DRIVE_LEVEL_V1_ID,
        filter_env_shape_v1::FILTER_ENV_SHAPE_V1_ID, filter_frf_v1::FILTER_FRF_V1_ID,
        filter_resonance_level_v1::FILTER_RESONANCE_LEVEL_V1_ID,
        filter_resonance_level_v2::FILTER_RESONANCE_LEVEL_V2_ID,
        filter_self_oscillation_v1::FILTER_SELF_OSCILLATION_V1_ID,
        filter_stage_drive_v1::FILTER_STAGE_DRIVE_V1_ID,
        level_nonlinearity_v1::LEVEL_NONLINEARITY_V1_ID, lfo_rate_law_v1::LFO_RATE_LAW_V1_ID,
        lfo_rate_law_v2::LFO_RATE_LAW_V2_ID, oscillator_pwm_static_v1::OSCILLATOR_PWM_STATIC_V1_ID,
        oscillator_two_spotcheck_v1::OSCILLATOR_TWO_SPOTCHECK_V1_ID,
        voice_variation_v1::VOICE_VARIATION_V1_ID,
    },
};

pub const EXTRACTOR_REVISION: u32 = 3;
pub const SUPPORTED_PROTOCOL_IDS: [&str; 19] = [
    CHAIN_LOOPBACK_V1_ID,
    CONTROL_LAW_PITCH_V1_ID,
    CONTROL_LAW_CUTOFF_V1_ID,
    CONTROL_LAW_RESONANCE_V1_ID,
    OSCILLATOR_PWM_STATIC_V1_ID,
    FILTER_FRF_V1_ID,
    AMP_ENV_SHAPE_V1_ID,
    FILTER_ENV_SHAPE_V1_ID,
    LFO_RATE_LAW_V1_ID,
    LFO_RATE_LAW_V2_ID,
    OSCILLATOR_TWO_SPOTCHECK_V1_ID,
    DRIVE_LEVEL_V1_ID,
    DRIFT_LONGFORM_V1_ID,
    LEVEL_NONLINEARITY_V1_ID,
    VOICE_VARIATION_V1_ID,
    FILTER_RESONANCE_LEVEL_V1_ID,
    FILTER_RESONANCE_LEVEL_V2_ID,
    FILTER_SELF_OSCILLATION_V1_ID,
    FILTER_STAGE_DRIVE_V1_ID,
];

const SPECTRUM_FRAMES: usize = 8_192;
const RESONANCE_SPECTRUM_FRAMES: usize = 131_072;
/// Analysis size for level-sweep takes whose peaks can be only a few hertz wide.
const FINE_RESONANCE_FRAMES: usize = 65_536;
const PASSBAND_MIN_HZ: f64 = 40.0;
const PASSBAND_MAX_HZ: f64 = 120.0;
const SELF_OSCILLATION_MIN_RMS: f64 = 1e-4; // -80 dBFS
const TRAJECTORY_WINDOW_FRAMES: usize = 4_096;
const TRAJECTORY_HOP_FRAMES: usize = 1_024;
const RESONANCE_PEAK_MIN_HZ: f64 = 30.0;
const RESONANCE_PEAK_MAX_HZ: f64 = 20_000.0;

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
        if (project.document().stimulus_output.is_some()
            && project.document().protocol.id == CHAIN_LOOPBACK_V1_ID)
            || ((project.document().target.id == crate::targets::prophet5_v1::TARGET_ID
                || project.document().schema_id == "synth-capture-project-v2")
                && crate::extraction::TierAExtractorV1.supports(&project.document().protocol))
        {
            return crate::extraction::TierAExtractorV1.extract(project, output);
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
            .map(|case| {
                let level_reference =
                    level_reference_frames(&self.protocol_id).and_then(|frames| {
                        level_matched_reference(&loaded, case.case, sample_rate_hz, frames)
                    });
                summarize_case(
                    &self.protocol_id,
                    case,
                    sample_rate_hz,
                    silence_rms,
                    if level_reference_frames(&self.protocol_id).is_some() {
                        level_reference.as_ref()
                    } else {
                        reference_spectrum.as_ref()
                    },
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

/// The open-filter take captured at the same noise level as `case`.
fn level_matched_reference(
    loaded: &[LoadedCase<'_>],
    case: &CaptureCase,
    sample_rate_hz: u32,
    frames: usize,
) -> Option<analysis::WelchSpectrum> {
    let level = noise_level(case)?;
    let reference = loaded.iter().find(|candidate| {
        candidate.case.id.ends_with("/reference") && noise_level(candidate.case) == Some(level)
    })?;
    analysis::welch_power_spectrum(&reference.samples, f64::from(sample_rate_hz), frames, 0.5)
}

/// Analysis size of the level-matched reference for protocols that use one.
fn level_reference_frames(protocol_id: &str) -> Option<usize> {
    match protocol_id {
        FILTER_RESONANCE_LEVEL_V1_ID => Some(SPECTRUM_FRAMES),
        FILTER_RESONANCE_LEVEL_V2_ID => Some(FINE_RESONANCE_FRAMES),
        _ => None,
    }
}

fn noise_level(case: &CaptureCase) -> Option<f32> {
    case.settings.iter().find_map(|setting| match setting {
        ParameterSetting::NoiseLevel(level) => Some(level.get()),
        _ => None,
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
        FILTER_RESONANCE_LEVEL_V1_ID => {
            resonance_level_metrics(samples, sample_rate_hz, reference_spectrum)
        }
        FILTER_RESONANCE_LEVEL_V2_ID => {
            resonance_level_v2_metrics(samples, sample_rate_hz, reference_spectrum)
        }
        FILTER_SELF_OSCILLATION_V1_ID => self_oscillation_metrics(samples, sample_rate_hz),
        AMP_ENV_SHAPE_V1_ID => envelope_metrics(loaded.case, samples, sample_rate_hz),
        FILTER_ENV_SHAPE_V1_ID => filter_envelope_metrics(samples, sample_rate_hz),
        LFO_RATE_LAW_V1_ID => modulation_metrics(loaded.case, samples, sample_rate_hz),
        LFO_RATE_LAW_V2_ID => modulation_metrics_v2(loaded.case, samples, sample_rate_hz),
        OSCILLATOR_TWO_SPOTCHECK_V1_ID => harmonic_metrics(loaded.case, samples, sample_rate_hz),
        DRIVE_LEVEL_V1_ID | LEVEL_NONLINEARITY_V1_ID | FILTER_STAGE_DRIVE_V1_ID => {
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
        FILTER_SELF_OSCILLATION_V1_ID => self_oscillation_onsets(cases),
        FILTER_RESONANCE_LEVEL_V2_ID => peak_gain_table(cases),
        _ => Value::Null,
    }
}

fn voice_variation_summary(cases: &[CaseSummary]) -> Value {
    let mut by_pitch = std::collections::BTreeMap::<u8, Vec<f64>>::new();
    for case in cases {
        if let (Some(note), Some(frequency)) =
            (case.midi_note, case.analysis["mean_frequency_hz"].as_f64())
            && frequency > 0.0
        {
            by_pitch.entry(note).or_default().push(frequency);
        }
    }
    let cents_by_pitch = by_pitch
        .iter()
        .map(|(note, frequencies)| {
            let mean = analysis::mean_f64(frequencies);
            let cents = frequencies
                .iter()
                .map(|frequency| 1200.0 * (frequency / mean).log2())
                .collect::<Vec<_>>();
            (*note, cents)
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let cents = cents_by_pitch
        .values()
        .flat_map(|values| values.iter().copied())
        .collect::<Vec<_>>();
    let residual_for_period = |period: usize| {
        let mut residuals = Vec::new();
        for values in cents_by_pitch.values() {
            if values.len() < period * 2 {
                return None;
            }
            let means = (0..period)
                .map(|slot| {
                    analysis::mean_f64(
                        &values
                            .iter()
                            .skip(slot)
                            .step_by(period)
                            .copied()
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>();
            residuals.extend(
                values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| value - means[index % period]),
            );
        }
        Some(analysis::std_f64(&residuals))
    };
    let residual_8 = residual_for_period(8);
    let residual_16 = residual_for_period(16);
    let inferred = match (residual_8, residual_16) {
        (Some(eight), Some(sixteen))
            if analysis::std_f64(&cents) >= 0.5 && eight < sixteen * 0.8 =>
        {
            Some(8)
        }
        (Some(eight), Some(sixteen))
            if analysis::std_f64(&cents) >= 0.5 && sixteen < eight * 0.8 =>
        {
            Some(16)
        }
        _ => None,
    };
    json!({
        "case_count": cases.len(),
        "frequency_observations": cents.len(),
        "aggregate_std_cents": finite((!cents.is_empty()).then(|| analysis::std_f64(&cents))),
        "period_8_residual_std_cents": finite(residual_8),
        "period_16_residual_std_cents": finite(residual_16),
        "per_pitch": cents_by_pitch.iter().map(|(note, values)| json!({
            "midi_note": note,
            "case_count": values.len(),
            "std_cents": finite((!values.is_empty()).then(|| analysis::std_f64(values))),
        })).collect::<Vec<_>>(),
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
    let floor_hz = points
        .iter()
        .map(|point| 2.0_f64.powf(point.1))
        .reduce(f64::min);
    let active = points
        .iter()
        .copied()
        .filter(|point| floor_hz.is_some_and(|floor| 2.0_f64.powf(point.1) > floor * 1.1))
        .collect::<Vec<_>>();
    let active_xs = active.iter().map(|point| point.0).collect::<Vec<_>>();
    let active_ys = active.iter().map(|point| point.1).collect::<Vec<_>>();
    let active_fit = analysis::linear_fit(&active_xs, &active_ys);
    json!({
        "measured_floor_hz": finite(floor_hz),
        "floor_case_count": points.len() - active.len(),
        "log2_frequency_fit": fit.map(|(slope, intercept, residual_octaves)| json!({
            "octaves_per_normalized_unit": slope,
            "intercept_log2_hz": intercept,
            "residual_rms_cents": residual_octaves * 1200.0,
            "points": points.len(),
        })),
        "active_range_log2_fit": active_fit.map(|(slope, intercept, residual_octaves)| json!({
            "octaves_per_normalized_unit": slope,
            "intercept_log2_hz": intercept,
            "residual_rms_cents": residual_octaves * 1200.0,
            "points": active.len(),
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
    let landmarks =
        spectral_landmarks_with_frames(samples, sample_rate_hz, RESONANCE_SPECTRUM_FRAMES);
    let audible = analysis::rms_f64(samples) >= SELF_OSCILLATION_MIN_RMS;
    json!({
        "method": "self_oscillation_spectrum_rms_gate_v2",
        "min_rms_dbfs": -80.0,
        "frequency_hz": audible.then_some(landmarks.dominant_frequency_hz).flatten(),
        "q": audible.then_some(landmarks.q).flatten(),
        "self_oscillating": audible && landmarks.dominant_frequency_hz.is_some(),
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

/// Tallest point of the output/reference ratio, smoothed over three bins to
/// keep single-bin noise scatter from setting the peak.
fn resonance_level_metrics(
    samples: &[f32],
    sample_rate_hz: u32,
    reference: Option<&analysis::WelchSpectrum>,
) -> Value {
    let spectrum =
        analysis::welch_power_spectrum(samples, f64::from(sample_rate_hz), SPECTRUM_FRAMES, 0.5);
    let peak = spectrum.zip(reference).and_then(|(spectrum, reference)| {
        spectrum
            .power
            .windows(3)
            .zip(reference.power.windows(3))
            .enumerate()
            .map(|(index, (output, input))| {
                let frequency_hz = (index + 1) as f64 * spectrum.bin_hz;
                let input = input.iter().sum::<f64>();
                let gain = if input > 1e-30 {
                    output.iter().sum::<f64>() / input
                } else {
                    0.0
                };
                (frequency_hz, gain)
            })
            .filter(|(frequency_hz, _)| {
                (RESONANCE_PEAK_MIN_HZ..=RESONANCE_PEAK_MAX_HZ).contains(frequency_hz)
            })
            .max_by(|left, right| left.1.total_cmp(&right.1))
    });
    let mut metrics = frf_metrics(samples, sample_rate_hz, reference);
    metrics["peak_frequency_hz"] = json!(peak.map(|(frequency_hz, _)| frequency_hz));
    metrics["peak_gain_db"] = json!(finite(
        peak.filter(|(_, gain)| *gain > 0.0)
            .map(|(_, gain)| 10.0 * gain.log10())
    ));
    metrics
}

/// Peak gain, peak frequency and 40-120 Hz passband gain against a
/// level-matched reference, at 2^16-point resolution and with no smoothing
/// wider than the three-bin sum the peak search uses.
fn resonance_level_v2_metrics(
    samples: &[f32],
    sample_rate_hz: u32,
    reference: Option<&analysis::WelchSpectrum>,
) -> Value {
    let spectrum = analysis::welch_power_spectrum(
        samples,
        f64::from(sample_rate_hz),
        FINE_RESONANCE_FRAMES,
        0.5,
    );
    let (mut peak_frequency_hz, mut peak_gain_db, mut peak_width_hz, mut passband_gain_db) =
        (None, None, None, None);
    if let (Some(spectrum), Some(reference)) = (spectrum.as_ref(), reference) {
        let bin_hz = spectrum.bin_hz;
        let gains = spectrum
            .power
            .windows(3)
            .zip(reference.power.windows(3))
            .enumerate()
            .map(|(index, (output, input))| {
                let input = input.iter().sum::<f64>();
                let gain = if input > 1e-30 {
                    output.iter().sum::<f64>() / input
                } else {
                    0.0
                };
                ((index + 1) as f64 * bin_hz, gain)
            })
            .collect::<Vec<_>>();
        let peak = gains
            .iter()
            .copied()
            .filter(|(frequency_hz, _)| {
                (RESONANCE_PEAK_MIN_HZ..=RESONANCE_PEAK_MAX_HZ).contains(frequency_hz)
            })
            .enumerate()
            .max_by(|left, right| left.1.1.total_cmp(&right.1.1));
        if let Some((_, (frequency_hz, gain))) = peak.filter(|(_, (_, gain))| *gain > 0.0) {
            peak_frequency_hz = Some(frequency_hz);
            peak_gain_db = finite(Some(10.0 * gain.log10()));
            let center = (frequency_hz / bin_hz).round() as usize - 1;
            let half = gain * 0.5;
            let lower = (0..=center)
                .rev()
                .find(|index| gains[*index].1 < half)
                .unwrap_or(0);
            let upper = (center..gains.len())
                .find(|index| gains[*index].1 < half)
                .unwrap_or(gains.len() - 1);
            peak_width_hz = Some((upper - lower) as f64 * bin_hz);
        }
        let band = |power: &[f64]| {
            power
                .iter()
                .enumerate()
                .filter(|(bin, _)| {
                    (PASSBAND_MIN_HZ..=PASSBAND_MAX_HZ).contains(&(*bin as f64 * bin_hz))
                })
                .map(|(_, value)| *value)
                .sum::<f64>()
        };
        let input = band(&reference.power);
        if input > 1e-30 {
            passband_gain_db = finite(Some(10.0 * (band(&spectrum.power) / input).log10()));
        }
    }
    json!({
        "analysis_frames": FINE_RESONANCE_FRAMES,
        "peak_frequency_hz": peak_frequency_hz,
        "peak_gain_db": peak_gain_db,
        "peak_width_3db_hz": peak_width_hz,
        "passband_gain_db_40_120_hz": passband_gain_db,
        "oscillation_line": analysis_line(samples, sample_rate_hz),
    })
}

fn analysis_line(samples: &[f32], sample_rate_hz: u32) -> Value {
    oscillation_line::detect_line(samples, f64::from(sample_rate_hz))
        .map_or(Value::Null, |report| report.to_json())
}

fn self_oscillation_metrics(samples: &[f32], sample_rate_hz: u32) -> Value {
    let mut metrics = match analysis_line(samples, sample_rate_hz) {
        Value::Object(map) => Value::Object(map),
        _ => json!({ "self_oscillating": false, "frequency_hz": null }),
    };
    metrics["min_rms_dbfs_gate"] = Value::Null;
    metrics
}

fn raw_resonance(case: &CaseSummary) -> Option<u16> {
    case.settings.iter().find_map(|setting| match setting {
        ParameterSetting::FilterResonance(value) => Some((value.get() * 127.0).round() as u16),
        _ => None,
    })
}

fn filter_poles_label(case: &CaseSummary) -> &'static str {
    case.settings
        .iter()
        .find_map(|setting| match setting {
            ParameterSetting::FilterPoles(crate::domain::FilterPoles::Two) => Some("two_pole"),
            ParameterSetting::FilterPoles(crate::domain::FilterPoles::Four) => Some("four_pole"),
            _ => None,
        })
        .unwrap_or("unspecified")
}

/// First oscillating raw step per filter mode and cutoff, and how far the
/// oscillation frequency sits from its value at the top step, in cents.
fn self_oscillation_onsets(cases: &[CaseSummary]) -> Value {
    let mut groups = std::collections::BTreeMap::<(String, u32), Vec<(u16, &CaseSummary)>>::new();
    for case in cases {
        if noise_level_of(case).is_some() {
            continue;
        }
        let (Some(raw), Some(cutoff)) = (raw_resonance(case), cutoff_of(case)) else {
            continue;
        };
        groups
            .entry((
                filter_poles_label(case).to_string(),
                (cutoff * 1000.0).round() as u32,
            ))
            .or_default()
            .push((raw, case));
    }
    let groups = groups
        .into_iter()
        .map(|((poles, cutoff_milli), mut steps)| {
            steps.sort_by_key(|(raw, _)| *raw);
            let oscillates =
                |case: &CaseSummary| case.analysis["self_oscillating"].as_bool().unwrap_or(false);
            let first = steps
                .iter()
                .find(|(_, case)| oscillates(case))
                .map(|(raw, _)| *raw);
            let top_frequency = steps
                .last()
                .filter(|(_, case)| oscillates(case))
                .and_then(|(_, case)| case.analysis["frequency_hz"].as_f64());
            json!({
                "filter_poles": poles,
                "cutoff_normalized": f64::from(cutoff_milli) / 1000.0,
                "first_oscillating_raw_step": first,
                "all_steps_above_first_oscillate": first.is_none_or(|first| {
                    steps.iter().filter(|(raw, _)| *raw >= first).all(|(_, case)| oscillates(case))
                }),
                "steps": steps.iter().map(|(raw, case)| {
                    let frequency = case.analysis["frequency_hz"].as_f64();
                    json!({
                        "raw_resonance": raw,
                        "self_oscillating": oscillates(case),
                        "frequency_hz": frequency,
                        "cents_from_top_step": frequency
                            .zip(top_frequency)
                            .filter(|_| oscillates(case))
                            .map(|(frequency, top)| 1200.0 * (frequency / top).log2()),
                        "rms_dbfs": case.rms_dbfs,
                        "peak": case.peak,
                        "prominence_db": case.analysis["prominence_db"],
                        "noise_floor_db": case.analysis["noise_floor_db"],
                        "line_width_hz": case.analysis["line_width_hz"],
                        "line_power_fraction": case.analysis["line_power_fraction"],
                        "rms_block_cv": case.analysis["rms_block_cv"],
                    })
                }).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();
    json!({ "onset_by_cutoff": groups })
}

fn noise_level_of(case: &CaseSummary) -> Option<f32> {
    case.settings.iter().find_map(|setting| match setting {
        ParameterSetting::NoiseLevel(level) => Some(level.get()),
        _ => None,
    })
}

fn cutoff_of(case: &CaseSummary) -> Option<f32> {
    case.settings.iter().find_map(|setting| match setting {
        ParameterSetting::FilterCutoffNormalized(value) => Some(value.get()),
        _ => None,
    })
}

/// Peak gain against noise level for each raw resonance step.
fn peak_gain_table(cases: &[CaseSummary]) -> Value {
    let mut table =
        std::collections::BTreeMap::<u16, std::collections::BTreeMap<String, Value>>::new();
    for case in cases {
        let (Some(raw), Some(level)) = (raw_resonance(case), noise_level_of(case)) else {
            continue;
        };
        if case.case_id.ends_with("/reference") {
            continue;
        }
        table.entry(raw).or_default().insert(
            format!("{level}"),
            json!({
                "peak_gain_db": case.analysis["peak_gain_db"],
                "peak_frequency_hz": case.analysis["peak_frequency_hz"],
                "passband_gain_db": case.analysis["passband_gain_db_40_120_hz"],
            }),
        );
    }
    json!({ "by_raw_resonance_and_noise_level": table })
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

fn modulation_metrics_v2(case: &CaptureCase, samples: &[f32], sample_rate_hz: u32) -> Value {
    let high_rate = case.settings.iter().any(|setting| {
        matches!(setting, ParameterSetting::LfoRate { normalized, .. } if normalized.get() > 0.8)
    });
    if high_rate {
        let sideband = case
            .expected_fundamental_hz
            .map(FrequencyHz::get)
            .and_then(|carrier| symmetric_fm_sideband_rate(samples, sample_rate_hz, carrier));
        return json!({
            "method": "symmetric_fm_sidebands",
            "rate_hz": sideband.map(|(rate, _)| rate),
            "sideband_relative_db": sideband.map(|(_, level)| level),
            "frequency_min_hz": null,
            "frequency_max_hz": null,
        });
    }
    let rate = zero_crossing_frequency_rate(samples, sample_rate_hz);
    json!({
        "method": "zero_crossing_frequency_spectrum",
        "rate_hz": rate,
        "sideband_relative_db": null,
        "frequency_min_hz": null,
        "frequency_max_hz": null,
    })
}

/// Estimate slow-to-mid audio-rate FM from the frequency of complete carrier
/// cycles. This avoids the coarse FFT pitch bins and spurious mean crossings
/// that make long, sub-hertz LFO captures appear to oscillate at a few hertz.
fn zero_crossing_frequency_rate(samples: &[f32], sample_rate_hz: u32) -> Option<f64> {
    const SERIES_RATE_HZ: f64 = 100.0;
    if sample_rate_hz == 0 {
        return None;
    }
    let crossings = samples
        .windows(2)
        .enumerate()
        .filter_map(|(index, pair)| {
            let (left, right) = (f64::from(pair[0]), f64::from(pair[1]));
            (left <= 0.0 && right > 0.0 && right > left)
                .then(|| (index as f64 - left / (right - left)) / f64::from(sample_rate_hz))
        })
        .collect::<Vec<_>>();
    if crossings.len() < 100 {
        return None;
    }
    let midpoints = crossings
        .windows(2)
        .map(|pair| ((pair[0] + pair[1]) * 0.5, 1.0 / (pair[1] - pair[0])))
        .filter(|(_, frequency)| frequency.is_finite())
        .collect::<Vec<_>>();
    if midpoints.len() < 50 {
        return None;
    }
    let first_time = midpoints.first()?.0;
    let last_time = midpoints.last()?.0;
    let count = ((last_time - first_time) * SERIES_RATE_HZ).floor() as usize;
    if count < 100 {
        return None;
    }
    let mut series = Vec::with_capacity(count);
    let mut cursor = 0;
    for index in 0..count {
        let time = first_time + index as f64 / SERIES_RATE_HZ;
        while cursor + 1 < midpoints.len() - 1 && midpoints[cursor + 1].0 < time {
            cursor += 1;
        }
        let (left_time, left_frequency) = midpoints[cursor];
        let (right_time, right_frequency) = midpoints[cursor + 1];
        let fraction = ((time - left_time) / (right_time - left_time)).clamp(0.0, 1.0);
        series.push(left_frequency + fraction * (right_frequency - left_frequency));
    }
    let mean = analysis::mean_f64(&series);
    let mut spectrum = series
        .into_iter()
        .map(|value| Complex::new(value - mean, 0.0))
        .collect::<Vec<_>>();
    FftPlanner::<f64>::new()
        .plan_fft_forward(count)
        .process(&mut spectrum);
    let first_bin = ((0.01 * count as f64 / SERIES_RATE_HZ).ceil() as usize).max(1);
    let last_bin = ((48.0 * count as f64 / SERIES_RATE_HZ).floor() as usize).min(count / 2);
    let (bin, peak) = (first_bin..=last_bin)
        .map(|bin| (bin, spectrum[bin].norm()))
        .max_by(|left, right| left.1.total_cmp(&right.1))?;
    // A non-modulated note has cycle-timing noise, but no meaningful FM peak.
    (2.0 * peak / count as f64 > 0.5).then_some(bin as f64 * SERIES_RATE_HZ / count as f64)
}

fn symmetric_fm_sideband_rate(
    samples: &[f32],
    sample_rate_hz: u32,
    carrier_hz: f64,
) -> Option<(f64, f64)> {
    let spectrum = analysis::welch_power_spectrum(
        samples,
        f64::from(sample_rate_hz),
        RESONANCE_SPECTRUM_FRAMES,
        0.5,
    )?;
    let power_near = |frequency_hz: f64| {
        let center = (frequency_hz / spectrum.bin_hz).round() as usize;
        let start = center.saturating_sub(2);
        let end = (center + 3).min(spectrum.power.len());
        spectrum.power[start..end].iter().copied().reduce(f64::max)
    };
    let carrier_power = power_near(carrier_hz)?;
    if carrier_power <= 0.0 {
        return None;
    }
    let first_bin = (50.0 / spectrum.bin_hz).ceil() as usize;
    let last_bin = (600.0 / spectrum.bin_hz).floor() as usize;
    let best = (first_bin..=last_bin)
        .filter_map(|bin| {
            let rate = bin as f64 * spectrum.bin_hz;
            let lower = carrier_hz - rate;
            let upper = carrier_hz + rate;
            if lower <= 0.0 || upper >= f64::from(sample_rate_hz) / 2.0 {
                return None;
            }
            let pair_power = power_near(lower)?.min(power_near(upper)?);
            Some((rate, pair_power))
        })
        .max_by(|left, right| left.1.total_cmp(&right.1))?;
    let relative_db = 10.0 * (best.1 / carrier_power).log10();
    (relative_db > -80.0).then_some((best.0, relative_db))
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
    spectral_landmarks_with_frames(samples, sample_rate_hz, SPECTRUM_FRAMES)
}

fn spectral_landmarks_with_frames(
    samples: &[f32],
    sample_rate_hz: u32,
    frames: usize,
) -> SpectralLandmarks {
    let frames = frames
        .min(samples.len().next_power_of_two() / 2)
        .max(SPECTRUM_FRAMES);
    let Some(spectrum) =
        analysis::welch_power_spectrum(samples, f64::from(sample_rate_hz), frames, 0.5)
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
    hasher.update(b"noctum-capture-protocol-suite-extractor\0");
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
        FILTER_RESONANCE_LEVEL_V1_ID => {
            "peak of the Welch output/reference power ratio against a level-matched reference"
        }
        AMP_ENV_SHAPE_V1_ID => "2 ms block-RMS envelope landmarks",
        FILTER_ENV_SHAPE_V1_ID => "windowed self-oscillation frequency trajectory",
        LFO_RATE_LAW_V1_ID => "windowed pitch trajectory and rising mean crossings",
        LFO_RATE_LAW_V2_ID => "long low-rate pitch trajectory and symmetric high-rate FM sidebands",
        OSCILLATOR_TWO_SPOTCHECK_V1_ID => "isolated oscillator-two pitch and harmonic ratios",
        DRIVE_LEVEL_V1_ID | LEVEL_NONLINEARITY_V1_ID | FILTER_STAGE_DRIVE_V1_ID => {
            "robust median cycle and complex harmonic ratios"
        }
        FILTER_RESONANCE_LEVEL_V2_ID => {
            "peak and 40-120 Hz passband of the 2^16-point Welch output/reference power ratio against a level-matched reference"
        }
        FILTER_SELF_OSCILLATION_V1_ID => {
            "strongest 2^16-point Welch line against the median spectral floor, required in every quarter of the take"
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
        FILTER_RESONANCE_LEVEL_V1_ID => vec![
            "Peak gain comes from independent noise takes, so it carries estimation scatter and under-reads peaks narrower than the analysis bins.",
        ],
        FILTER_RESONANCE_LEVEL_V2_ID => vec![
            "Peak gain comes from independent noise takes and is summed over three 1.46 Hz bins, so it under-reads peaks narrower than that and carries estimation scatter. Takes at or above self-oscillation onset measure the oscillation line against noise, not a small-signal gain.",
        ],
        FILTER_SELF_OSCILLATION_V1_ID => vec![
            "Oscillation means a line at least 20 dB over the median floor in the whole take and in each quarter, holding at least half the spectral power, with block-RMS variation of at most 0.15. A near-onset filter ringing on its own noise is narrow-band but its envelope wanders, so it is rejected; the raw prominence, line fraction and variation are reported for borderline steps. Floor and line powers are dB re 1.0 per-bin Welch power, not dBFS RMS.",
        ],
        FILTER_STAGE_DRIVE_V1_ID => vec![
            "Output RMS and harmonic ratios depend on the Peak's master level, which is not part of the project; compare ratios within one project.",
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
            CaseSummary, LoadedCase, SUPPORTED_PROTOCOL_IDS, cutoff_fit, envelope_metrics,
            estimate_series_rate, level_matched_reference, peak_gain_table,
            resonance_level_metrics, resonance_level_v2_metrics, resonance_metrics,
            self_oscillation_metrics, self_oscillation_onsets, spectral_landmarks,
            symmetric_fm_sideband_rate, voice_variation_summary, zero_crossing_frequency_rate,
        },
        protocols::CaptureProtocol,
    };

    #[test]
    fn registry_has_every_phase_two_protocol_once() {
        let unique = SUPPORTED_PROTOCOL_IDS
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), 19);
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
    fn sideband_estimator_recovers_fast_fm_without_trajectory_aliasing() {
        for rate in [150.0, 500.0] {
            let samples = (0..96_000 * 3)
                .map(|index| {
                    let time = index as f64 / 96_000.0;
                    (0.3 * (2.0 * std::f64::consts::PI * 2093.0 * time
                        + 0.1 * (2.0 * std::f64::consts::PI * rate * time).sin())
                    .sin()) as f32
                })
                .collect::<Vec<_>>();
            let estimated = symmetric_fm_sideband_rate(&samples, 96_000, 2093.0).unwrap();
            assert!((estimated.0 - rate).abs() < 1.0, "{estimated:?}");
        }
    }

    #[test]
    fn cycle_timing_recovers_slow_and_mid_lfo_rates() {
        for (rate, seconds) in [(0.2, 30.0), (3.25, 8.0), (42.0, 3.0)] {
            let sample_rate = 96_000.0;
            let mut phase = 0.0_f64;
            let samples = (0..(sample_rate * seconds) as usize)
                .map(|index| {
                    let time = index as f64 / sample_rate;
                    let frequency =
                        2_093.0 + 200.0 * (2.0 * std::f64::consts::PI * rate * time).sin();
                    phase += frequency / sample_rate;
                    phase = phase.fract();
                    (2.0 * phase - 1.0) as f32
                })
                .collect::<Vec<_>>();
            let measured = zero_crossing_frequency_rate(&samples, 96_000).unwrap();
            assert!((measured - rate).abs() < 0.15, "{rate}: {measured}");
        }
    }

    #[test]
    fn silent_resonance_residue_does_not_count_as_self_oscillation() {
        let residue = sine(120.0, 96_000.0, 192_000, 1e-10);
        let audible = sine(120.0, 96_000.0, 192_000, 0.01);
        assert_eq!(
            resonance_metrics(&residue, 96_000)["self_oscillating"],
            false
        );
        assert_eq!(
            resonance_metrics(&audible, 96_000)["self_oscillating"],
            true
        );
    }

    #[test]
    fn resonance_level_metrics_report_the_peak_over_a_level_matched_reference() {
        let protocol = crate::protocols::filter_resonance_level_v1::FilterResonanceLevelV1;
        let config = protocol.default_config("peak-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        // One reference per level at a distinct amplitude, then a 50% level take.
        let loaded = [(&cases[0], 0.1), (&cases[6], 0.2), (&cases[12], 0.4)]
            .into_iter()
            .map(|(case, amplitude)| LoadedCase {
                case,
                samples: noise(192_000, amplitude),
                wav_sha256: String::new(),
            })
            .collect::<Vec<_>>();
        let reference =
            level_matched_reference(&loaded, &cases[7], 96_000, super::SPECTRUM_FRAMES).unwrap();
        let output = resonator(&loaded[1].samples, 2_000.0, 96_000.0);

        let metrics = resonance_level_metrics(&output, 96_000, Some(&reference));

        assert!((metrics["peak_frequency_hz"].as_f64().unwrap() - 2_000.0).abs() < 24.0);
        // Unity at DC with Q = 10 puts the peak 20 dB up.
        assert!((metrics["peak_gain_db"].as_f64().unwrap() - 20.0).abs() < 1.5);
    }

    #[test]
    fn voice_variation_centers_each_pitch_before_aggregation() {
        let cases = [
            (36, 65.40),
            (36, 65.41),
            (36, 65.39),
            (36, 65.40),
            (60, 261.62),
            (60, 261.63),
            (60, 261.61),
            (60, 261.62),
        ]
        .into_iter()
        .map(|(note, frequency)| CaseSummary {
            case_id: format!("note-{note}"),
            wav_sha256: String::new(),
            midi_note: Some(note),
            settings: Vec::new(),
            rms_dbfs: None,
            peak: 0.0,
            dc: 0.0,
            analysis: serde_json::json!({"mean_frequency_hz": frequency}),
        })
        .collect::<Vec<_>>();
        let summary = voice_variation_summary(&cases);
        assert!(summary["aggregate_std_cents"].as_f64().unwrap() < 1.0);
        assert_eq!(summary["per_pitch"].as_array().unwrap().len(), 2);
        assert_eq!(summary["voice_identity_assigned"], false);
    }

    #[test]
    fn cutoff_fit_separates_real_floor_from_active_log_law() {
        let cases = (0..8)
            .map(|index| {
                let normalized = index as f32 / 7.0;
                let frequency = if index < 3 {
                    20.0
                } else {
                    20.0 * 2.0_f64.powf(10.0 * (f64::from(normalized) - 2.0 / 7.0))
                };
                CaseSummary {
                    case_id: format!("cutoff-{index}"),
                    wav_sha256: String::new(),
                    midi_note: None,
                    settings: vec![crate::domain::ParameterSetting::FilterCutoffNormalized(
                        crate::domain::UnitInterval::try_new(normalized).unwrap(),
                    )],
                    rms_dbfs: None,
                    peak: 0.0,
                    dc: 0.0,
                    analysis: serde_json::json!({"frequency_hz": frequency}),
                }
            })
            .collect::<Vec<_>>();
        let fit = cutoff_fit(&cases);
        assert_eq!(fit["floor_case_count"], 3);
        assert!(
            fit["active_range_log2_fit"]["residual_rms_cents"]
                .as_f64()
                .unwrap()
                < 0.01
        );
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

    #[test]
    fn level_v2_metrics_report_peak_and_passband_at_fine_resolution() {
        let input = noise(768_000, 0.2);
        let output = resonator(&input, 2_000.0, 96_000.0);
        let reference = crate::extraction::analysis::welch_power_spectrum(
            &input,
            96_000.0,
            super::FINE_RESONANCE_FRAMES,
            0.5,
        )
        .unwrap();
        let metrics = resonance_level_v2_metrics(&output, 96_000, Some(&reference));
        // A Q = 10 peak is ~200 Hz wide, so independent-noise scatter can move
        // the tallest bin anywhere within its half-width.
        assert!((metrics["peak_frequency_hz"].as_f64().unwrap() - 2_000.0).abs() < 100.0);
        assert!((metrics["peak_gain_db"].as_f64().unwrap() - 20.0).abs() < 3.0);
        // The biquad has unity gain at DC, so the 40-120 Hz passband reads 0 dB.
        assert!(
            metrics["passband_gain_db_40_120_hz"]
                .as_f64()
                .unwrap()
                .abs()
                < 1.0
        );
        assert!(metrics["peak_width_3db_hz"].as_f64().unwrap() > 0.0);
        assert_eq!(metrics["oscillation_line"]["self_oscillating"], false);
    }

    #[test]
    fn self_oscillation_metrics_flag_a_steady_line_and_ignore_noise() {
        let tone = sine(640.5, 96_000.0, 768_000, 0.01);
        let hum = noise(768_000, 1e-5);
        let with_line = tone
            .iter()
            .zip(&hum)
            .map(|(a, b)| a + b)
            .collect::<Vec<_>>();
        let metrics = self_oscillation_metrics(&with_line, 96_000);
        assert_eq!(metrics["self_oscillating"], true);
        assert!((metrics["frequency_hz"].as_f64().unwrap() - 640.5).abs() < 0.1);
        assert_eq!(
            self_oscillation_metrics(&hum, 96_000)["self_oscillating"],
            false
        );
        assert_eq!(
            self_oscillation_metrics(&[0.0; 768_000], 96_000)["self_oscillating"],
            false
        );
    }

    fn oscillation_case(raw: u16, frequency: Option<f64>, cutoff: f32) -> CaseSummary {
        CaseSummary {
            case_id: format!("step-{raw}"),
            wav_sha256: String::new(),
            midi_note: None,
            settings: vec![
                crate::domain::ParameterSetting::FilterPoles(crate::domain::FilterPoles::Four),
                crate::domain::ParameterSetting::FilterCutoffNormalized(
                    crate::domain::UnitInterval::try_new(cutoff).unwrap(),
                ),
                crate::domain::ParameterSetting::FilterResonance(
                    crate::domain::UnitInterval::try_new(f32::from(raw) / 127.0).unwrap(),
                ),
            ],
            rms_dbfs: None,
            peak: 0.0,
            dc: 0.0,
            analysis: serde_json::json!({
                "self_oscillating": frequency.is_some(),
                "frequency_hz": frequency,
            }),
        }
    }

    #[test]
    fn onset_report_finds_first_oscillating_step_and_cents_from_the_top() {
        let cases = [
            oscillation_case(110, None, 0.5),
            oscillation_case(111, None, 0.5),
            oscillation_case(112, Some(640.0 * 2f64.powf(-20.0 / 1200.0)), 0.5),
            oscillation_case(127, Some(640.0), 0.5),
            oscillation_case(110, None, 0.7),
            oscillation_case(127, Some(2_600.0), 0.7),
        ];
        let report = self_oscillation_onsets(&cases);
        let groups = report["onset_by_cutoff"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["cutoff_normalized"], 0.5);
        assert_eq!(groups[0]["first_oscillating_raw_step"], 112);
        assert_eq!(groups[1]["first_oscillating_raw_step"], 127);
        let cents = groups[0]["steps"][2]["cents_from_top_step"]
            .as_f64()
            .unwrap();
        assert!((cents + 20.0).abs() < 1e-6);
        assert!(groups[0]["steps"][0]["cents_from_top_step"].is_null());
    }

    #[test]
    fn peak_gain_table_is_keyed_by_raw_step_then_noise_level() {
        let case = |raw: u16, level: f32, gain: f64| {
            let mut case = oscillation_case(raw, None, 0.5);
            case.settings
                .push(crate::domain::ParameterSetting::NoiseLevel(
                    crate::domain::UnitInterval::try_new(level).unwrap(),
                ));
            case.analysis = serde_json::json!({"peak_gain_db": gain});
            case
        };
        let table = peak_gain_table(&[case(114, 0.25, 30.0), case(114, 1.0, 24.0)]);
        let row = &table["by_raw_resonance_and_noise_level"]["114"];
        assert_eq!(row["0.25"]["peak_gain_db"], 30.0);
        assert_eq!(row["1"]["peak_gain_db"], 24.0);
    }

    fn noise(frames: usize, amplitude: f32) -> Vec<f32> {
        let mut state = 0x2545_F491_u32;
        (0..frames)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                amplitude * ((state as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }

    /// RBJ low-pass biquad with Q = 10.
    fn resonator(input: &[f32], frequency: f64, sample_rate: f64) -> Vec<f32> {
        let omega = 2.0 * std::f64::consts::PI * frequency / sample_rate;
        let alpha = omega.sin() / 20.0;
        let b0 = (1.0 - omega.cos()) / 2.0;
        let (a0, a1, a2) = (1.0 + alpha, -2.0 * omega.cos(), 1.0 - alpha);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        input
            .iter()
            .map(|sample| {
                let x0 = f64::from(*sample);
                let y0 = (b0 * (x0 + 2.0 * x1 + x2) - a1 * y1 - a2 * y2) / a0;
                (x2, x1, y2, y1) = (x1, x0, y1, y0);
                y0 as f32
            })
            .collect()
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
