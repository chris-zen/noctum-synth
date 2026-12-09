//! Measurements of rendered audio that an AI client can reason about.
//!
//! The client cannot listen, so a render is summarised as numbers that map to
//! what a sound designer hears: loudness and headroom, envelope shape,
//! brightness and spectral balance, pitch, rhythm, stereo width, and movement.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use serde_json::{Value, json};

use crate::mcp::{notes::note_name, round_sig};

/// Rendered stereo audio and engine observations.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
    pub limiter_engaged: bool,
    pub max_voices: usize,
    /// Times (s) of each note-off, for release analysis.
    pub releases: Vec<f32>,
}

impl Rendered {
    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(left, right)| 0.5 * (left + right))
            .collect()
    }
}

/// RMS envelope hop.
const ENVELOPE_HOP_S: f32 = 0.005;
/// Points in the summarised envelope.
const ENVELOPE_POINTS: usize = 24;
/// Spectrum analysis window.
const SPECTRUM_FFT: usize = 4096;
/// Levels below this count as silence.
const SILENCE_DB: f32 = -70.0;
/// Onsets need this much rise over [`ONSET_SPAN_S`].
const ONSET_RISE_DB: f32 = 6.0;
const ONSET_SPAN_S: f32 = 0.02;
/// Shortest gap between two onsets.
const ONSET_MIN_GAP_S: f32 = 0.05;
const MAX_ONSETS: usize = 64;
const MAX_PARTIALS: usize = 8;
/// Pitch search range.
const PITCH_MIN_HZ: f32 = 27.5;
const PITCH_MAX_HZ: f32 = 2_000.0;
/// Spectrogram image size.
const SPECTROGRAM_WIDTH: usize = 480;
const SPECTROGRAM_HEIGHT: usize = 240;
const SPECTROGRAM_FFT: usize = 2048;
const SPECTROGRAM_MIN_HZ: f32 = 30.0;
const SPECTROGRAM_FLOOR_DB: f32 = -90.0;

/// Spectral bands reported as energy shares.
const BANDS: [(&str, f32, f32); 6] = [
    ("sub_20_60hz", 20.0, 60.0),
    ("bass_60_250hz", 60.0, 250.0),
    ("low_mid_250_1khz", 250.0, 1_000.0),
    ("mid_1_4khz", 1_000.0, 4_000.0),
    ("high_4_10khz", 4_000.0, 10_000.0),
    ("air_10khz_up", 10_000.0, 24_000.0),
];

/// Every measurement of `rendered` as JSON.
pub fn analyse(rendered: &Rendered) -> Value {
    let mono = rendered.mono();
    let rate = rendered.sample_rate as f32;
    let envelope = rms_envelope(&mono, rate);
    let hop = ENVELOPE_HOP_S;
    let onsets = detect_onsets(&envelope, hop);
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(SPECTRUM_FFT);
    let spectrum = average_spectrum(&mono, &fft);
    json!({
        "duration_s": round_sig(mono.len() as f32 / rate),
        "sample_rate": rendered.sample_rate,
        "levels": levels(rendered, &mono),
        "envelope": envelope_summary(&envelope, hop, &rendered.releases),
        "spectrum": spectrum_summary(&spectrum, rate),
        "pitch": overall_pitch(&mono, rate, &envelope, hop),
        "onsets": onset_summary(&onsets, &mono, rate),
        "stereo": stereo(rendered),
        "amplitude_modulation": amplitude_modulation(&envelope, hop, &rendered.releases),
        "max_voices": rendered.max_voices,
        "output_limiter_engaged": rendered.limiter_engaged,
    })
}

fn levels(rendered: &Rendered, mono: &[f32]) -> Value {
    let all = rendered.left.iter().chain(&rendered.right);
    let non_finite = all.clone().filter(|sample| !sample.is_finite()).count();
    let peak = all
        .clone()
        .filter(|sample| sample.is_finite())
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let clipped = all.filter(|sample| sample.abs() >= 1.0).count();
    let rms = rms(mono);
    let dc = mono.iter().map(|sample| f64::from(*sample)).sum::<f64>() / mono.len().max(1) as f64;
    json!({
        "peak_dbfs": round_sig(db(peak)),
        "rms_dbfs": round_sig(db(rms)),
        "crest_factor_db": round_sig(db(peak) - db(rms)),
        "dc_offset": round_sig(dc as f32),
        "clipped_samples": clipped,
        "non_finite_samples": non_finite,
        "silent": db(peak) < SILENCE_DB,
    })
}

/// RMS level per hop, in dBFS.
fn rms_envelope(mono: &[f32], rate: f32) -> Vec<f32> {
    let hop = ((ENVELOPE_HOP_S * rate) as usize).max(1);
    mono.chunks(hop).map(|chunk| db(rms(chunk))).collect()
}

fn envelope_summary(envelope: &[f32], hop: f32, releases: &[f32]) -> Value {
    if envelope.is_empty() {
        return json!(null);
    }
    let (peak_index, peak_db) =
        envelope
            .iter()
            .copied()
            .enumerate()
            .fold((0, f32::MIN), |best, (index, level)| {
                if level > best.1 { (index, level) } else { best }
            });
    let points: Vec<Value> = (0..ENVELOPE_POINTS)
        .map(|point| {
            let start = point * envelope.len() / ENVELOPE_POINTS;
            let end = ((point + 1) * envelope.len() / ENVELOPE_POINTS).max(start + 1);
            let level = envelope[start..end.min(envelope.len())]
                .iter()
                .copied()
                .fold(f32::MIN, f32::max);
            json!([round_sig(start as f32 * hop), round_sig(level)])
        })
        .collect();
    let first_release = releases.iter().copied().fold(f32::INFINITY, f32::min);
    let last_release = releases.iter().copied().fold(0.0f32, f32::max);
    let release_index = (last_release / hop) as usize;
    let sustain_index = ((first_release / hop) as usize).saturating_sub(2);
    let attack = attack_time(envelope, peak_index, peak_db, hop);
    let decay_12 = envelope[peak_index..]
        .iter()
        .position(|level| *level < peak_db - 12.0)
        .map(|offset| round_sig(offset as f32 * hop));
    let sustain = (first_release.is_finite() && sustain_index > peak_index)
        .then(|| envelope.get(sustain_index))
        .flatten()
        .map(|level| round_sig(level - peak_db));
    let release = if releases.is_empty() || release_index >= envelope.len() {
        None
    } else {
        let start = envelope[release_index];
        envelope[release_index..]
            .iter()
            .position(|level| *level < (start - 40.0).max(SILENCE_DB))
            .map(|offset| round_sig(offset as f32 * hop))
    };
    json!({
        "peak_db": round_sig(peak_db),
        "time_to_peak_s": round_sig(peak_index as f32 * hop),
        "attack_10_90_s": attack,
        "decay_to_minus_12db_s": decay_12,
        "sustain_level_db_rel_peak": sustain,
        "release_to_minus_40db_s": release,
        "end_level_db": round_sig(*envelope.last().unwrap_or(&SILENCE_DB)),
        "points_s_db": points,
        "note": "points are [time_s, max RMS dBFS] over equal slices of the render",
    })
}

/// 10% to 90% rise time (in linear amplitude) before the peak.
fn attack_time(envelope: &[f32], peak_index: usize, peak_db: f32, hop: f32) -> Value {
    let low = peak_db + 20.0 * 0.1f32.log10();
    let high = peak_db + 20.0 * 0.9f32.log10();
    let rise = &envelope[..=peak_index];
    let start = rise.iter().position(|level| *level >= low);
    let end = rise.iter().position(|level| *level >= high);
    match (start, end) {
        (Some(start), Some(end)) if end >= start => json!(round_sig((end - start) as f32 * hop)),
        _ => json!(null),
    }
}

/// Hops where the level rises sharply after a quieter stretch.
fn detect_onsets(envelope: &[f32], hop: f32) -> Vec<usize> {
    let span = ((ONSET_SPAN_S / hop) as usize).max(1);
    let gap = ((ONSET_MIN_GAP_S / hop) as usize).max(1);
    let mut onsets: Vec<usize> = Vec::new();
    for index in 0..envelope.len() {
        let before = if index >= span {
            envelope[index - span]
        } else {
            SILENCE_DB - 30.0
        };
        let rising = envelope[index] - before.max(SILENCE_DB - 30.0) >= ONSET_RISE_DB
            && envelope[index] > SILENCE_DB + 10.0;
        let spaced = onsets.last().is_none_or(|last| index - last >= gap);
        if rising && spaced {
            onsets.push(index.saturating_sub(span / 2));
            if onsets.len() == MAX_ONSETS {
                break;
            }
        }
    }
    onsets
}

fn onset_summary(onsets: &[usize], mono: &[f32], rate: f32) -> Value {
    let hop = ENVELOPE_HOP_S;
    let times: Vec<f32> = onsets.iter().map(|index| *index as f32 * hop).collect();
    let events: Vec<Value> = times
        .iter()
        .enumerate()
        .map(|(index, time)| {
            let next = times.get(index + 1).copied().unwrap_or(time + 0.25);
            let start = ((time + 0.03).min(next) * rate) as usize;
            let end = ((next * rate) as usize).min(start + 4_096).min(mono.len());
            let pitch = mono
                .get(start..end)
                .and_then(|window| estimate_pitch(window, rate));
            let mut event = json!({ "time_s": round_sig(*time) });
            if let Some(pitch) = pitch {
                event["pitch"] = pitch_json(pitch);
            }
            event
        })
        .collect();
    let intervals: Vec<f32> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let rhythm = (!intervals.is_empty()).then(|| {
        let mean = intervals.iter().sum::<f32>() / intervals.len() as f32;
        let spread = (intervals
            .iter()
            .map(|ioi| (ioi - mean).powi(2))
            .sum::<f32>()
            / intervals.len() as f32)
            .sqrt();
        json!({
            "mean_interval_s": round_sig(mean),
            "interval_spread_s": round_sig(spread),
            "notes_per_minute": round_sig(60.0 / mean),
        })
    });
    json!({
        "count": events.len(),
        "truncated": events.len() == MAX_ONSETS,
        "events": events,
        "rhythm": rhythm,
    })
}

/// Pitch of the loudest stretch of the render.
fn overall_pitch(mono: &[f32], rate: f32, envelope: &[f32], hop: f32) -> Value {
    let Some(loudest) = envelope
        .iter()
        .enumerate()
        .max_by(|left, right| left.1.total_cmp(right.1))
        .map(|(index, _)| index)
    else {
        return json!(null);
    };
    let center = (loudest as f32 * hop * rate) as usize;
    let start = center.saturating_sub(2_048);
    let end = (start + 4_096).min(mono.len());
    mono.get(start..end)
        .and_then(|window| estimate_pitch(window, rate))
        .map_or(json!(null), pitch_json)
}

/// Fundamental estimate and its confidence via the YIN difference function.
fn estimate_pitch(window: &[f32], rate: f32) -> Option<(f32, f32)> {
    let min_lag = (rate / PITCH_MAX_HZ) as usize;
    let max_lag = ((rate / PITCH_MIN_HZ) as usize).min(window.len() / 2);
    if max_lag <= min_lag + 2 || db(rms(window)) < SILENCE_DB + 10.0 {
        return None;
    }
    let size = window.len() - max_lag;
    let mut difference = vec![0.0f32; max_lag + 1];
    for (lag, value) in difference.iter_mut().enumerate().skip(1) {
        *value = (0..size)
            .map(|index| (window[index] - window[index + lag]).powi(2))
            .sum();
    }
    let mut running = 0.0;
    let mut normalized = vec![1.0f32; max_lag + 1];
    for lag in 1..=max_lag {
        running += difference[lag];
        normalized[lag] = if running > 0.0 {
            difference[lag] * lag as f32 / running
        } else {
            1.0
        };
    }
    let threshold = 0.15;
    let mut lag = (min_lag..max_lag)
        .find(|lag| normalized[*lag] < threshold)
        .or_else(|| {
            (min_lag..max_lag)
                .min_by(|left, right| normalized[*left].total_cmp(&normalized[*right]))
        })?;
    while lag + 1 < max_lag && normalized[lag + 1] < normalized[lag] {
        lag += 1;
    }
    let refined = if lag > 0 && lag < max_lag {
        let (before, here, after) = (normalized[lag - 1], normalized[lag], normalized[lag + 1]);
        let denominator = before - 2.0 * here + after;
        if denominator.abs() > f32::EPSILON {
            lag as f32 + 0.5 * (before - after) / denominator
        } else {
            lag as f32
        }
    } else {
        lag as f32
    };
    let confidence = (1.0 - normalized[lag]).clamp(0.0, 1.0);
    (confidence > 0.5).then_some((rate / refined, confidence))
}

fn pitch_json((hz, confidence): (f32, f32)) -> Value {
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    let nearest = midi.round().clamp(0.0, 127.0);
    json!({
        "hz": round_sig(hz),
        "note": note_name(nearest as u8),
        "midi": nearest as u8,
        "cents_off": round_sig((midi - nearest) * 100.0),
        "confidence": round_sig(confidence),
    })
}

/// Mean power spectrum (Welch, Hann window, 50% overlap) over non-silent frames.
fn average_spectrum(mono: &[f32], fft: &Arc<dyn Fft<f32>>) -> Vec<f32> {
    let size = fft.len();
    let window = hann(size);
    let mut sum = vec![0.0f32; size / 2 + 1];
    let mut frames = 0;
    let mut buffer = vec![Complex32::default(); size];
    let mut start = 0;
    while start + size <= mono.len() {
        let segment = &mono[start..start + size];
        start += size / 2;
        if db(rms(segment)) < SILENCE_DB {
            continue;
        }
        for (slot, (sample, weight)) in buffer.iter_mut().zip(segment.iter().zip(&window)) {
            *slot = Complex32::new(sample * weight, 0.0);
        }
        fft.process(&mut buffer);
        for (bin, value) in sum.iter_mut().zip(&buffer) {
            *bin += value.norm_sqr();
        }
        frames += 1;
    }
    if frames > 0 {
        sum.iter_mut().for_each(|bin| *bin /= frames as f32);
    }
    sum
}

fn spectrum_summary(power: &[f32], rate: f32) -> Value {
    let bin_hz = rate / (2.0 * (power.len() - 1) as f32);
    let total: f32 = power.iter().skip(1).sum();
    if total <= f32::EPSILON {
        return json!(null);
    }
    let centroid = power
        .iter()
        .enumerate()
        .skip(1)
        .map(|(bin, value)| bin as f32 * bin_hz * value)
        .sum::<f32>()
        / total;
    let mut cumulative = 0.0;
    let rolloff_bin = power
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, value)| {
            cumulative += **value;
            cumulative >= 0.85 * total
        })
        .map_or(power.len() - 1, |(bin, _)| bin);
    let audible: Vec<f32> = power
        .iter()
        .enumerate()
        .filter(|(bin, _)| (20.0..=20_000.0).contains(&(*bin as f32 * bin_hz)))
        .map(|(_, value)| value + 1e-20)
        .collect();
    let geometric =
        (audible.iter().map(|value| value.ln()).sum::<f32>() / audible.len() as f32).exp();
    let arithmetic = audible.iter().sum::<f32>() / audible.len() as f32;
    let bands: serde_json::Map<String, Value> = BANDS
        .iter()
        .map(|(name, low, high)| {
            let energy: f32 = power
                .iter()
                .enumerate()
                .filter(|(bin, _)| {
                    let hz = *bin as f32 * bin_hz;
                    hz >= *low && hz < *high
                })
                .map(|(_, value)| value)
                .sum();
            ((*name).to_owned(), json!(round_sig(100.0 * energy / total)))
        })
        .collect();
    json!({
        "centroid_hz": round_sig(centroid),
        "rolloff_85_hz": round_sig(rolloff_bin as f32 * bin_hz),
        "flatness": round_sig(geometric / arithmetic),
        "band_energy_percent": bands,
        "strongest_partials": partials(power, bin_hz),
        "note": "flatness near 0 is tonal, near 1 noise-like; centroid tracks brightness",
    })
}

/// Strongest spectral peaks, loudest first, in dB relative to the strongest.
fn partials(power: &[f32], bin_hz: f32) -> Vec<Value> {
    let mut peaks: Vec<(usize, f32)> = (2..power.len() - 2)
        .filter(|bin| {
            let value = power[*bin];
            value > power[bin - 1]
                && value >= power[bin + 1]
                && value > power[bin - 2]
                && value >= power[bin + 2]
        })
        .map(|bin| (bin, power[bin]))
        .collect();
    peaks.sort_by(|left, right| right.1.total_cmp(&left.1));
    let strongest = peaks.first().map_or(1.0, |peak| peak.1);
    let mut chosen: Vec<(usize, f32)> = Vec::new();
    for peak in peaks {
        if chosen.len() == MAX_PARTIALS {
            break;
        }
        // Skip window side lobes of a peak already listed.
        if chosen.iter().all(|kept| kept.0.abs_diff(peak.0) > 3) {
            chosen.push(peak);
        }
    }
    chosen
        .into_iter()
        .filter(|(_, value)| 10.0 * (value / strongest).log10() > -60.0)
        .map(|(bin, value)| {
            let (left, here, right) = (power[bin - 1].sqrt(), value.sqrt(), power[bin + 1].sqrt());
            let denominator = left - 2.0 * here + right;
            let offset = if denominator.abs() > f32::EPSILON {
                0.5 * (left - right) / denominator
            } else {
                0.0
            };
            json!({
                "hz": round_sig((bin as f32 + offset) * bin_hz),
                "db_rel": round_sig(10.0 * (value / strongest).log10()),
            })
        })
        .collect()
}

fn stereo(rendered: &Rendered) -> Value {
    let (mut left_power, mut right_power, mut cross, mut mid, mut side) =
        (0.0f64, 0.0, 0.0, 0.0, 0.0);
    for (left, right) in rendered.left.iter().zip(&rendered.right) {
        let (left, right) = (f64::from(*left), f64::from(*right));
        left_power += left * left;
        right_power += right * right;
        cross += left * right;
        mid += (0.5 * (left + right)).powi(2);
        side += (0.5 * (left - right)).powi(2);
    }
    let correlation = if left_power > 0.0 && right_power > 0.0 {
        cross / (left_power * right_power).sqrt()
    } else {
        1.0
    };
    json!({
        "correlation": round_sig(correlation as f32),
        "side_to_mid_db": round_sig(10.0 * ((side + 1e-20) / (mid + 1e-20)).log10() as f32),
        "balance_db_left_minus_right": round_sig(10.0 * ((left_power + 1e-20) / (right_power + 1e-20)).log10() as f32),
        "note": "correlation 1 is mono, near 0 very wide; side_to_mid below -30 dB is effectively mono",
    })
}

/// Dominant level wobble (tremolo/LFO on amplitude or filter) while notes are held.
fn amplitude_modulation(envelope: &[f32], hop: f32, releases: &[f32]) -> Value {
    let end_time = releases.iter().copied().fold(f32::INFINITY, f32::min);
    let end = if end_time.is_finite() {
        ((end_time / hop) as usize).min(envelope.len())
    } else {
        envelope.len()
    };
    let start = ((0.15 / hop) as usize).min(end);
    let segment = &envelope[start..end];
    if segment.len() < (1.0 / hop) as usize || segment.iter().any(|level| *level < SILENCE_DB) {
        return json!(null);
    }
    let mean = segment.iter().sum::<f32>() / segment.len() as f32;
    let length = segment.len() as f32;
    // Remove the straight-line trend so a slow decay does not read as modulation.
    let slope = {
        let center = (length - 1.0) / 2.0;
        let numerator: f32 = segment
            .iter()
            .enumerate()
            .map(|(index, level)| (index as f32 - center) * (level - mean))
            .sum();
        let denominator: f32 = (0..segment.len())
            .map(|index| (index as f32 - center).powi(2))
            .sum();
        numerator / denominator
    };
    let center = (length - 1.0) / 2.0;
    let detrended: Vec<f32> = segment
        .iter()
        .enumerate()
        .map(|(index, level)| level - mean - slope * (index as f32 - center))
        .collect();
    let duration = length * hop;
    let (best_hz, best_amplitude) = (1..=200)
        .map(|step| step as f32 * 0.1)
        .filter(|hz| hz * duration >= 1.5)
        .map(|hz| {
            let (sine, cosine) =
                detrended
                    .iter()
                    .enumerate()
                    .fold((0.0, 0.0), |(s, c), (index, value)| {
                        let phase = std::f32::consts::TAU * hz * index as f32 * hop;
                        (s + value * phase.sin(), c + value * phase.cos())
                    });
            (hz, 2.0 * (sine * sine + cosine * cosine).sqrt() / length)
        })
        .fold((0.0, 0.0), |best, candidate| {
            if candidate.1 > best.1 {
                candidate
            } else {
                best
            }
        });
    if best_amplitude < 0.5 {
        return json!({ "detected": false });
    }
    json!({
        "detected": true,
        "rate_hz": round_sig(best_hz),
        "depth_db_peak_to_peak": round_sig(2.0 * best_amplitude),
    })
}

/// Log-frequency spectrogram as an RGB PNG.
pub fn spectrogram_png(mono: &[f32], rate: f32) -> Option<Vec<u8>> {
    if mono.len() < SPECTROGRAM_FFT {
        return None;
    }
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(SPECTROGRAM_FFT);
    let window = hann(SPECTROGRAM_FFT);
    let max_start = mono.len() - SPECTROGRAM_FFT;
    let columns = SPECTROGRAM_WIDTH.min(max_start / 64 + 1);
    let nyquist = rate / 2.0;
    let max_hz = nyquist.min(20_000.0);
    let bin_hz = rate / SPECTROGRAM_FFT as f32;
    let mut levels = vec![SPECTROGRAM_FLOOR_DB; columns * SPECTROGRAM_HEIGHT];
    let mut buffer = vec![Complex32::default(); SPECTROGRAM_FFT];
    for column in 0..columns {
        let start = if columns > 1 {
            column * max_start / (columns - 1)
        } else {
            0
        };
        for (slot, (sample, weight)) in buffer
            .iter_mut()
            .zip(mono[start..start + SPECTROGRAM_FFT].iter().zip(&window))
        {
            *slot = Complex32::new(sample * weight, 0.0);
        }
        fft.process(&mut buffer);
        let scale = 2.0 / window.iter().sum::<f32>();
        for row in 0..SPECTROGRAM_HEIGHT {
            let low = log_frequency(row, max_hz);
            let high = log_frequency(row + 1, max_hz);
            let low_bin = ((low / bin_hz) as usize).max(1);
            let high_bin = ((high / bin_hz) as usize)
                .max(low_bin + 1)
                .min(SPECTROGRAM_FFT / 2);
            let magnitude = buffer[low_bin..high_bin]
                .iter()
                .map(|value| value.norm())
                .fold(0.0f32, f32::max)
                * scale;
            let image_row = SPECTROGRAM_HEIGHT - 1 - row;
            levels[image_row * columns + column] = db(magnitude).max(SPECTROGRAM_FLOOR_DB);
        }
    }
    let mut pixels = Vec::with_capacity(levels.len() * 3);
    for level in levels {
        pixels.extend_from_slice(&heat(1.0 - level / SPECTROGRAM_FLOOR_DB));
    }
    let mut png_bytes = Vec::new();
    {
        let mut encoder =
            png::Encoder::new(&mut png_bytes, columns as u32, SPECTROGRAM_HEIGHT as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
    }
    Some(png_bytes)
}

/// Lower edge of spectrogram row `row`, spaced logarithmically from 30 Hz.
fn log_frequency(row: usize, max_hz: f32) -> f32 {
    let fraction = row as f32 / SPECTROGRAM_HEIGHT as f32;
    SPECTROGRAM_MIN_HZ * (max_hz / SPECTROGRAM_MIN_HZ).powf(fraction)
}

/// Dark-to-bright colour ramp for 0..1.
fn heat(value: f32) -> [u8; 3] {
    let value = value.clamp(0.0, 1.0);
    let red = (value * 3.0).clamp(0.0, 1.0);
    let green = (value * 3.0 - 1.0).clamp(0.0, 1.0);
    let blue = (value * 3.0 - 2.0)
        .clamp(0.0, 1.0)
        .max(0.25 * (1.0 - value * 3.0).max(0.0));
    [
        (red * 255.0) as u8,
        (green * 255.0) as u8,
        (blue * 255.0) as u8,
    ]
}

/// Standard base64 for MCP image content.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(char::from(
                    ALPHABET[((value >> (18 - 6 * index)) & 63) as usize],
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn hann(size: usize) -> Vec<f32> {
    (0..size)
        .map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / size as f32).cos())
        .collect()
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples
        .iter()
        .filter(|sample| sample.is_finite())
        .map(|sample| f64::from(*sample).powi(2))
        .sum();
    (sum / samples.len() as f64).sqrt() as f32
}

fn db(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-9).log10()
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use crate::mcp::analysis::{Rendered, analyse, base64, spectrogram_png};

    const RATE: u32 = 48_000;

    #[test]
    fn sine_reports_level_pitch_and_brightness() {
        let sine: Vec<f32> = (0..RATE)
            .map(|index| 0.5 * (TAU * 220.0 * index as f32 / RATE as f32).sin())
            .collect();
        let report = analyse(&stereo(sine, vec![1.0]));
        let rms = report["levels"]["rms_dbfs"].as_f64().unwrap();
        assert!((rms - (-9.03)).abs() < 0.1, "rms {rms}");
        assert_eq!(report["pitch"]["note"], "A2");
        let hz = report["pitch"]["hz"].as_f64().unwrap();
        assert!((hz - 220.0).abs() < 1.0, "pitch {hz}");
        let centroid = report["spectrum"]["centroid_hz"].as_f64().unwrap();
        assert!((centroid - 220.0).abs() < 30.0, "centroid {centroid}");
        let partial = report["spectrum"]["strongest_partials"][0]["hz"]
            .as_f64()
            .unwrap();
        assert!((partial - 220.0).abs() < 2.0, "partial {partial}");
        assert_eq!(report["stereo"]["correlation"], 1.0);
        assert_eq!(report["levels"]["silent"], false);
    }

    #[test]
    fn linear_attack_is_measured() {
        let samples: Vec<f32> = (0..RATE)
            .map(|index| {
                let time = index as f32 / RATE as f32;
                (time / 0.2).min(1.0) * 0.5 * (TAU * 440.0 * time).sin()
            })
            .collect();
        let report = analyse(&stereo(samples, vec![1.0]));
        let attack = report["envelope"]["attack_10_90_s"].as_f64().unwrap();
        assert!((attack - 0.16).abs() < 0.02, "attack {attack}");
    }

    #[test]
    fn note_train_gives_onsets_rhythm_and_pitches() {
        let mut samples = vec![0.0f32; RATE as usize * 2];
        let notes = [220.0, 330.0, 440.0, 330.0];
        for (step, hz) in notes.iter().enumerate() {
            let start = step * RATE as usize / 2;
            for index in 0..(RATE as usize / 4) {
                let time = index as f32 / RATE as f32;
                samples[start + index] = 0.4 * (TAU * hz * time).sin();
            }
        }
        let report = analyse(&stereo(samples, vec![0.25, 0.75, 1.25, 1.75]));
        assert_eq!(report["onsets"]["count"], 4);
        let interval = report["onsets"]["rhythm"]["mean_interval_s"]
            .as_f64()
            .unwrap();
        assert!((interval - 0.5).abs() < 0.02, "interval {interval}");
        assert_eq!(report["onsets"]["events"][2]["pitch"]["note"], "A3");
    }

    #[test]
    fn tremolo_rate_is_found() {
        let samples: Vec<f32> = (0..RATE * 2)
            .map(|index| {
                let time = index as f32 / RATE as f32;
                let level = 0.5 * (1.0 + 0.5 * (TAU * 5.0 * time).sin());
                level * (TAU * 300.0 * time).sin()
            })
            .collect();
        let report = analyse(&stereo(samples, vec![2.0]));
        assert_eq!(report["amplitude_modulation"]["detected"], true);
        let rate = report["amplitude_modulation"]["rate_hz"].as_f64().unwrap();
        assert!((rate - 5.0).abs() < 0.2, "rate {rate}");
    }

    #[test]
    fn silence_is_flagged_and_spectrogram_is_a_png() {
        let report = analyse(&stereo(vec![0.0; RATE as usize], vec![0.5]));
        assert_eq!(report["levels"]["silent"], true);
        let noise: Vec<f32> = (0..RATE).map(|_| fastrand::f32() - 0.5).collect();
        let png = spectrogram_png(&noise, RATE as f32).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    fn stereo(samples: Vec<f32>, releases: Vec<f32>) -> Rendered {
        Rendered {
            right: samples.clone(),
            left: samples,
            sample_rate: RATE,
            limiter_engaged: false,
            max_voices: 1,
            releases,
        }
    }
}
