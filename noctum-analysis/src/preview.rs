//! Whole-file measurements of a rendered sound: levels, envelope, spectrum,
//! pitch, onsets, stereo width and tremolo.
//!
//! These describe a short render as one event. Per-note analysis of references
//! is separate.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use crate::{
    audio::{db, rms},
    spectrum::hann_periodic,
};

/// Levels below this count as silence.
pub const SILENCE_DB: f32 = -70.0;
/// Most onsets reported.
pub const MAX_ONSETS: usize = 64;
/// RMS envelope hop.
const ENVELOPE_HOP_S: f32 = 0.005;
/// Points in the summarised envelope.
const ENVELOPE_POINTS: usize = 24;
/// Spectrum analysis window.
const SPECTRUM_FFT: usize = 4096;
/// Onsets need this much rise over [`ONSET_SPAN_S`].
const ONSET_RISE_DB: f32 = 6.0;
const ONSET_SPAN_S: f32 = 0.02;
/// Shortest gap between two onsets.
const ONSET_MIN_GAP_S: f32 = 0.05;
const MAX_PARTIALS: usize = 8;
/// Pitch search range.
const PITCH_MIN_HZ: f32 = 27.5;
const PITCH_MAX_HZ: f32 = 2_000.0;
/// Spectral bands reported as energy shares.
const BANDS: [(&str, f32, f32); 6] = [
    ("sub_20_60hz", 20.0, 60.0),
    ("bass_60_250hz", 60.0, 250.0),
    ("low_mid_250_1khz", 250.0, 1_000.0),
    ("mid_1_4khz", 1_000.0, 4_000.0),
    ("high_4_10khz", 4_000.0, 10_000.0),
    ("air_10khz_up", 10_000.0, 24_000.0),
];

/// Every measurement of one stereo render.
#[derive(Debug, Clone)]
pub struct Preview {
    pub duration_s: f32,
    pub levels: Levels,
    pub envelope: Option<EnvelopeSummary>,
    pub spectrum: Option<SpectrumSummary>,
    /// Pitch of the loudest stretch.
    pub pitch: Option<Pitch>,
    /// At most [`MAX_ONSETS`].
    pub onsets: Vec<Onset>,
    /// Present with two onsets or more.
    pub rhythm: Option<Rhythm>,
    pub stereo: StereoSummary,
    pub tremolo: Tremolo,
}

#[derive(Debug, Clone, Copy)]
pub struct Levels {
    pub peak_db: f32,
    pub rms_db: f32,
    pub dc_offset: f32,
    pub clipped_samples: usize,
    pub non_finite_samples: usize,
}

impl Levels {
    pub fn is_silent(&self) -> bool {
        self.peak_db < SILENCE_DB
    }
}

#[derive(Debug, Clone)]
pub struct EnvelopeSummary {
    pub peak_db: f32,
    pub time_to_peak_s: f32,
    pub attack_10_90_s: Option<f32>,
    pub decay_to_minus_12db_s: Option<f32>,
    pub sustain_level_db_rel_peak: Option<f32>,
    pub release_to_minus_40db_s: Option<f32>,
    pub end_level_db: f32,
    /// `(time_s, level_db)` outline over equal slices.
    pub points: Vec<(f32, f32)>,
}

#[derive(Debug, Clone)]
pub struct SpectrumSummary {
    pub centroid_hz: f32,
    pub rolloff_85_hz: f32,
    pub flatness: f32,
    /// Band name and its share of the energy in percent.
    pub band_energy_percent: Vec<(&'static str, f32)>,
    /// Loudest first.
    pub partials: Vec<Partial>,
}

#[derive(Debug, Clone, Copy)]
pub struct Partial {
    pub hz: f32,
    /// Relative to the strongest partial.
    pub db_rel: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pitch {
    pub hz: f32,
    /// 0..1.
    pub confidence: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Onset {
    pub time_s: f32,
    pub pitch: Option<Pitch>,
}

#[derive(Debug, Clone, Copy)]
pub struct Rhythm {
    pub mean_interval_s: f32,
    pub interval_spread_s: f32,
    pub notes_per_minute: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct StereoSummary {
    pub correlation: f32,
    pub side_to_mid_db: f32,
    pub balance_db_left_minus_right: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tremolo {
    /// Too short, or silent while held.
    Unmeasurable,
    Absent,
    Detected {
        rate_hz: f32,
        depth_db_peak_to_peak: f32,
    },
}

/// Measures `left` and `right`. `releases` are the note-off times in seconds.
pub fn measure(left: &[f32], right: &[f32], sample_rate: u32, releases: &[f32]) -> Preview {
    let mono: Vec<f32> = left
        .iter()
        .zip(right)
        .map(|(left, right)| 0.5 * (left + right))
        .collect();
    let rate = sample_rate as f32;
    let envelope = rms_envelope(&mono, rate);
    let hop = ENVELOPE_HOP_S;
    let onset_hops = detect_onsets(&envelope, hop);
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(SPECTRUM_FFT);
    let spectrum = average_spectrum(&mono, &fft);
    Preview {
        duration_s: mono.len() as f32 / rate,
        levels: levels(left, right, &mono),
        envelope: envelope_summary(&envelope, hop, releases),
        spectrum: spectrum_summary(&spectrum, rate),
        pitch: overall_pitch(&mono, rate, &envelope, hop),
        onsets: onsets(&onset_hops, &mono, rate),
        rhythm: rhythm(&onset_hops),
        stereo: stereo(left, right),
        tremolo: tremolo(&envelope, hop, releases),
    }
}

/// Fundamental estimate via the YIN difference function.
pub fn estimate_pitch(window: &[f32], rate: f32) -> Option<Pitch> {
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
    (confidence > 0.5).then_some(Pitch {
        hz: rate / refined,
        confidence,
    })
}

fn levels(left: &[f32], right: &[f32], mono: &[f32]) -> Levels {
    let all = left.iter().chain(right);
    let non_finite = all.clone().filter(|sample| !sample.is_finite()).count();
    let peak = all
        .clone()
        .filter(|sample| sample.is_finite())
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let clipped = all.filter(|sample| sample.abs() >= 1.0).count();
    let dc = mono.iter().map(|sample| f64::from(*sample)).sum::<f64>() / mono.len().max(1) as f64;
    Levels {
        peak_db: db(peak),
        rms_db: db(rms(mono)),
        dc_offset: dc as f32,
        clipped_samples: clipped,
        non_finite_samples: non_finite,
    }
}

/// RMS level per hop, in dBFS.
fn rms_envelope(mono: &[f32], rate: f32) -> Vec<f32> {
    let hop = ((ENVELOPE_HOP_S * rate) as usize).max(1);
    mono.chunks(hop).map(|chunk| db(rms(chunk))).collect()
}

fn envelope_summary(envelope: &[f32], hop: f32, releases: &[f32]) -> Option<EnvelopeSummary> {
    if envelope.is_empty() {
        return None;
    }
    let (peak_index, peak_db) =
        envelope
            .iter()
            .copied()
            .enumerate()
            .fold((0, f32::MIN), |best, (index, level)| {
                if level > best.1 { (index, level) } else { best }
            });
    let points = (0..ENVELOPE_POINTS)
        .map(|point| {
            let start = point * envelope.len() / ENVELOPE_POINTS;
            let end = ((point + 1) * envelope.len() / ENVELOPE_POINTS).max(start + 1);
            let level = envelope[start..end.min(envelope.len())]
                .iter()
                .copied()
                .fold(f32::MIN, f32::max);
            (start as f32 * hop, level)
        })
        .collect();
    let first_release = releases.iter().copied().fold(f32::INFINITY, f32::min);
    let last_release = releases.iter().copied().fold(0.0f32, f32::max);
    let release_index = (last_release / hop) as usize;
    let sustain_index = ((first_release / hop) as usize).saturating_sub(2);
    let decay_12 = envelope[peak_index..]
        .iter()
        .position(|level| *level < peak_db - 12.0)
        .map(|offset| offset as f32 * hop);
    let sustain = (first_release.is_finite() && sustain_index > peak_index)
        .then(|| envelope.get(sustain_index))
        .flatten()
        .map(|level| level - peak_db);
    let release = if releases.is_empty() || release_index >= envelope.len() {
        None
    } else {
        let start = envelope[release_index];
        envelope[release_index..]
            .iter()
            .position(|level| *level < (start - 40.0).max(SILENCE_DB))
            .map(|offset| offset as f32 * hop)
    };
    Some(EnvelopeSummary {
        peak_db,
        time_to_peak_s: peak_index as f32 * hop,
        attack_10_90_s: attack_time(envelope, peak_index, peak_db, hop),
        decay_to_minus_12db_s: decay_12,
        sustain_level_db_rel_peak: sustain,
        release_to_minus_40db_s: release,
        end_level_db: *envelope.last().unwrap_or(&SILENCE_DB),
        points,
    })
}

/// 10% to 90% rise time (in linear amplitude) before the peak.
fn attack_time(envelope: &[f32], peak_index: usize, peak_db: f32, hop: f32) -> Option<f32> {
    let low = peak_db + 20.0 * 0.1f32.log10();
    let high = peak_db + 20.0 * 0.9f32.log10();
    let rise = &envelope[..=peak_index];
    let start = rise.iter().position(|level| *level >= low);
    let end = rise.iter().position(|level| *level >= high);
    match (start, end) {
        (Some(start), Some(end)) if end >= start => Some((end - start) as f32 * hop),
        _ => None,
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

fn onsets(hops: &[usize], mono: &[f32], rate: f32) -> Vec<Onset> {
    let times = onset_times(hops);
    times
        .iter()
        .enumerate()
        .map(|(index, time)| {
            let next = times.get(index + 1).copied().unwrap_or(time + 0.25);
            let start = ((time + 0.03).min(next) * rate) as usize;
            let end = ((next * rate) as usize).min(start + 4_096).min(mono.len());
            let pitch = mono
                .get(start..end)
                .and_then(|window| estimate_pitch(window, rate));
            Onset {
                time_s: *time,
                pitch,
            }
        })
        .collect()
}

fn onset_times(hops: &[usize]) -> Vec<f32> {
    hops.iter()
        .map(|index| *index as f32 * ENVELOPE_HOP_S)
        .collect()
}

fn rhythm(hops: &[usize]) -> Option<Rhythm> {
    let times = onset_times(hops);
    let intervals: Vec<f32> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    (!intervals.is_empty()).then(|| {
        let mean = intervals.iter().sum::<f32>() / intervals.len() as f32;
        let spread = (intervals
            .iter()
            .map(|ioi| (ioi - mean).powi(2))
            .sum::<f32>()
            / intervals.len() as f32)
            .sqrt();
        Rhythm {
            mean_interval_s: mean,
            interval_spread_s: spread,
            notes_per_minute: 60.0 / mean,
        }
    })
}

/// Pitch of the loudest stretch of the render.
fn overall_pitch(mono: &[f32], rate: f32, envelope: &[f32], hop: f32) -> Option<Pitch> {
    let loudest = envelope
        .iter()
        .enumerate()
        .max_by(|left, right| left.1.total_cmp(right.1))
        .map(|(index, _)| index)?;
    let center = (loudest as f32 * hop * rate) as usize;
    let start = center.saturating_sub(2_048);
    let end = (start + 4_096).min(mono.len());
    mono.get(start..end)
        .and_then(|window| estimate_pitch(window, rate))
}

/// Mean power spectrum (Welch, Hann window, 50% overlap) over non-silent frames.
fn average_spectrum(mono: &[f32], fft: &Arc<dyn Fft<f32>>) -> Vec<f32> {
    let size = fft.len();
    let window = hann_periodic(size);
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

fn spectrum_summary(power: &[f32], rate: f32) -> Option<SpectrumSummary> {
    let bin_hz = rate / (2.0 * (power.len() - 1) as f32);
    let total: f32 = power.iter().skip(1).sum();
    if total <= f32::EPSILON {
        return None;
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
    let bands = BANDS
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
            (*name, 100.0 * energy / total)
        })
        .collect();
    Some(SpectrumSummary {
        centroid_hz: centroid,
        rolloff_85_hz: rolloff_bin as f32 * bin_hz,
        flatness: geometric / arithmetic,
        band_energy_percent: bands,
        partials: partials(power, bin_hz),
    })
}

/// Strongest spectral peaks, loudest first.
fn partials(power: &[f32], bin_hz: f32) -> Vec<Partial> {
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
            Partial {
                hz: (bin as f32 + offset) * bin_hz,
                db_rel: 10.0 * (value / strongest).log10(),
            }
        })
        .collect()
}

/// How alike the two channels are.
pub fn stereo(left: &[f32], right: &[f32]) -> StereoSummary {
    let (mut left_power, mut right_power, mut cross, mut mid, mut side) =
        (0.0f64, 0.0, 0.0, 0.0, 0.0);
    for (left, right) in left.iter().zip(right) {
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
    StereoSummary {
        correlation: correlation as f32,
        side_to_mid_db: 10.0 * ((side + 1e-20) / (mid + 1e-20)).log10() as f32,
        balance_db_left_minus_right: 10.0
            * ((left_power + 1e-20) / (right_power + 1e-20)).log10() as f32,
    }
}

/// Dominant level wobble (tremolo/LFO on amplitude or filter) while notes are held.
fn tremolo(envelope: &[f32], hop: f32, releases: &[f32]) -> Tremolo {
    let end_time = releases.iter().copied().fold(f32::INFINITY, f32::min);
    let end = if end_time.is_finite() {
        ((end_time / hop) as usize).min(envelope.len())
    } else {
        envelope.len()
    };
    let start = ((0.15 / hop) as usize).min(end);
    let segment = &envelope[start..end];
    if segment.len() < (1.0 / hop) as usize || segment.iter().any(|level| *level < SILENCE_DB) {
        return Tremolo::Unmeasurable;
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
        return Tremolo::Absent;
    }
    Tremolo::Detected {
        rate_hz: best_hz,
        depth_db_peak_to_peak: 2.0 * best_amplitude,
    }
}
