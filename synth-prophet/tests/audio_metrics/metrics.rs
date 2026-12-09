//! Compact audio metrics for comparing renders by sound, not by sample.
//!
//! A [`Metrics`] summary holds per-10 ms RMS curves of both channels, peak and DC,
//! third-octave band levels of the averaged mono spectrum, the spectral centroid and
//! the strongest spectral peak. [`Differences`] measures how far two summaries are
//! apart in decibels, hertz or cents.

use rustfft::{FftPlanner, num_complex::Complex};
use serde_json::{Value, json};

pub const SAMPLE_RATE: f32 = 48_000.0;
pub const RMS_FRAME: usize = 480;
const FFT_SIZE: usize = 4096;
const FFT_HOP: usize = 2048;
const FLOOR_DB: f32 = -120.0;
const BAND_FIRST: i32 = -13;
const BAND_LAST: i32 = 17;

/// Levels below this are ignored when comparing curves (inaudible, dominated by rounding).
pub const COMPARE_FLOOR_DB: f32 = -70.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub rms_left_db: Vec<f32>,
    pub rms_right_db: Vec<f32>,
    /// Mean-square level of the whole clip (both channels), in dB.
    pub rms_overall_db: f32,
    /// 10th, 50th and 90th percentile of the frame levels of the mono mix.
    pub rms_percentiles_db: [f32; 3],
    pub peak_db: f32,
    pub dc: f32,
    pub band_db: Vec<f32>,
    pub centroid_hz: f32,
    pub peak_hz: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Differences {
    pub rms_max_db: f32,
    pub rms_mean_db: f32,
    pub rms_overall_db: f32,
    pub rms_percentiles_db: f32,
    pub peak_db: f32,
    pub dc: f32,
    pub band_max_db: f32,
    pub band_mean_db: f32,
    pub centroid_rel: f32,
    pub peak_hz_cents: f32,
}

/// Analyses interleaved stereo audio rendered at [`SAMPLE_RATE`].
pub fn analyse(interleaved: &[f32]) -> Metrics {
    let left: Vec<f32> = interleaved.iter().step_by(2).copied().collect();
    let right: Vec<f32> = interleaved.iter().skip(1).step_by(2).copied().collect();
    let mono: Vec<f32> = left
        .iter()
        .zip(&right)
        .map(|(l, r)| 0.5 * (l + r))
        .collect();

    let peak = interleaved.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let dc = mono.iter().sum::<f32>() / mono.len().max(1) as f32;
    let spectrum = average_power_spectrum(&mono);
    let (centroid_hz, peak_hz) = centroid_and_peak(&spectrum);

    Metrics {
        rms_left_db: rms_curve(&left),
        rms_right_db: rms_curve(&right),
        rms_overall_db: to_db_amplitude(
            (interleaved.iter().map(|s| s * s).sum::<f32>() / interleaved.len().max(1) as f32)
                .sqrt(),
        ),
        rms_percentiles_db: percentiles(&rms_curve(&mono)),
        peak_db: to_db_amplitude(peak),
        dc,
        band_db: band_levels(&spectrum),
        centroid_hz,
        peak_hz,
    }
}

impl Metrics {
    pub fn to_json(&self) -> Value {
        json!({
            "rms_left_db": round_all(&self.rms_left_db),
            "rms_right_db": round_all(&self.rms_right_db),
            "rms_overall_db": round(self.rms_overall_db),
            "rms_percentiles_db": round_all(&self.rms_percentiles_db),
            "peak_db": round(self.peak_db),
            "dc": f64::from(self.dc),
            "band_db": round_all(&self.band_db),
            "centroid_hz": round(self.centroid_hz),
            "peak_hz": round(self.peak_hz),
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let list = |key: &str| -> Option<Vec<f32>> {
            value[key]
                .as_array()?
                .iter()
                .map(|v| v.as_f64().map(|v| v as f32))
                .collect()
        };
        let number = |key: &str| value[key].as_f64().map(|v| v as f32);
        Some(Self {
            rms_left_db: list("rms_left_db")?,
            rms_right_db: list("rms_right_db")?,
            rms_overall_db: number("rms_overall_db")?,
            rms_percentiles_db: list("rms_percentiles_db")?.try_into().ok()?,
            peak_db: number("peak_db")?,
            dc: number("dc")?,
            band_db: list("band_db")?,
            centroid_hz: number("centroid_hz")?,
            peak_hz: number("peak_hz")?,
        })
    }

    /// How far `other` is from `self` (the reference).
    pub fn differences(&self, other: &Self) -> Differences {
        let mut rms_diffs = Vec::new();
        for (a, b) in [
            (&self.rms_left_db, &other.rms_left_db),
            (&self.rms_right_db, &other.rms_right_db),
        ] {
            for i in 0..a.len().max(b.len()) {
                let (x, y) = (
                    a.get(i).copied().unwrap_or(FLOOR_DB),
                    b.get(i).copied().unwrap_or(FLOOR_DB),
                );
                if x.max(y) > COMPARE_FLOOR_DB {
                    rms_diffs.push((x - y).abs());
                }
            }
        }
        let band_diffs: Vec<f32> = self
            .band_db
            .iter()
            .zip(&other.band_db)
            .filter(|(a, b)| a.max(**b) > COMPARE_FLOOR_DB)
            .map(|(a, b)| (a - b).abs())
            .collect();
        Differences {
            rms_max_db: max_of(&rms_diffs),
            rms_mean_db: mean_of(&rms_diffs),
            rms_overall_db: (self.rms_overall_db - other.rms_overall_db).abs(),
            rms_percentiles_db: self
                .rms_percentiles_db
                .iter()
                .zip(&other.rms_percentiles_db)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max),
            peak_db: (self.peak_db - other.peak_db).abs(),
            dc: (self.dc - other.dc).abs(),
            band_max_db: max_of(&band_diffs),
            band_mean_db: mean_of(&band_diffs),
            centroid_rel: ((self.centroid_hz - other.centroid_hz) / self.centroid_hz.max(1.0))
                .abs(),
            peak_hz_cents: 1200.0
                * (other.peak_hz.max(1.0) / self.peak_hz.max(1.0))
                    .log2()
                    .abs(),
        }
    }
}

/// Largest accepted [`Differences`]. Values come from the measured spread of the
/// legacy engine itself (see `plans/vectorisation/01-voice-migration.md`, 4.3).
#[derive(Clone, Copy, Debug)]
pub struct Tolerances {
    pub rms_max_db: f32,
    pub rms_mean_db: f32,
    pub rms_overall_db: f32,
    pub rms_percentiles_db: f32,
    pub peak_db: f32,
    pub dc: f32,
    pub band_max_db: f32,
    pub band_mean_db: f32,
    pub centroid_rel: f32,
    pub peak_hz_cents: f32,
}

impl Tolerances {
    /// Scenarios without random streams: legacy renders differ by at most 0.002 dB
    /// across SIMD widths; the limits leave about 25x headroom.
    pub const DETERMINISTIC: Self = Self {
        rms_max_db: 0.05,
        rms_mean_db: 0.02,
        rms_overall_db: 0.02,
        rms_percentiles_db: 0.05,
        peak_db: 0.05,
        dc: 0.0005,
        band_max_db: 0.05,
        band_mean_db: 0.02,
        centroid_rel: 0.002,
        peak_hz_cents: 1.0,
    };

    /// Scenarios driven by noise, slop or sample-and-hold: only statistics are
    /// compared. Per-frame curves and the strongest-peak pitch are not meaningful
    /// when the random sequence differs, so they are not limited.
    pub const RANDOM: Self = Self {
        rms_max_db: f32::INFINITY,
        rms_mean_db: f32::INFINITY,
        rms_overall_db: 0.5,
        rms_percentiles_db: 2.0,
        peak_db: 1.5,
        dc: 0.001,
        band_max_db: 6.0,
        band_mean_db: 2.5,
        centroid_rel: 0.25,
        peak_hz_cents: f32::INFINITY,
    };
}

impl Differences {
    /// Lists every difference that exceeds `tolerances`; `Ok` when none does.
    pub fn check(&self, tolerances: &Tolerances) -> Result<(), String> {
        let t = tolerances;
        let limits = [
            ("rms_max_db", self.rms_max_db, t.rms_max_db),
            ("rms_mean_db", self.rms_mean_db, t.rms_mean_db),
            ("rms_overall_db", self.rms_overall_db, t.rms_overall_db),
            (
                "rms_percentiles_db",
                self.rms_percentiles_db,
                t.rms_percentiles_db,
            ),
            ("peak_db", self.peak_db, t.peak_db),
            ("dc", self.dc, t.dc),
            ("band_max_db", self.band_max_db, t.band_max_db),
            ("band_mean_db", self.band_mean_db, t.band_mean_db),
            ("centroid_rel", self.centroid_rel, t.centroid_rel),
            ("peak_hz_cents", self.peak_hz_cents, t.peak_hz_cents),
        ];
        let failures: Vec<String> = limits
            .iter()
            .filter(|(_, value, limit)| value > limit)
            .map(|(name, value, limit)| format!("{name} {value:.4} > {limit}"))
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join(", "))
        }
    }
}

fn rms_curve(channel: &[f32]) -> Vec<f32> {
    channel
        .chunks(RMS_FRAME)
        .map(|frame| {
            let mean_square = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
            to_db_amplitude(mean_square.sqrt())
        })
        .collect()
}

/// 10th, 50th and 90th percentile of the frame levels that are above the compare floor.
fn percentiles(curve: &[f32]) -> [f32; 3] {
    let mut audible: Vec<f32> = curve
        .iter()
        .copied()
        .filter(|&db| db > COMPARE_FLOOR_DB)
        .collect();
    if audible.is_empty() {
        return [FLOOR_DB; 3];
    }
    audible.sort_by(f32::total_cmp);
    let at = |fraction: f32| audible[((audible.len() - 1) as f32 * fraction).round() as usize];
    [at(0.1), at(0.5), at(0.9)]
}

fn average_power_spectrum(mono: &[f32]) -> Vec<f32> {
    let window: Vec<f32> = (0..FFT_SIZE)
        .map(|i| 0.5 - 0.5 * (core::f32::consts::TAU * i as f32 / FFT_SIZE as f32).cos())
        .collect();
    let window_power: f32 = window.iter().map(|w| w * w).sum();
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
    let mut power = vec![0.0f32; FFT_SIZE / 2 + 1];
    let mut frames = 0;
    let mut start = 0;
    while start + FFT_SIZE <= mono.len() {
        let mut buffer: Vec<Complex<f32>> = (0..FFT_SIZE)
            .map(|i| Complex::new(mono[start + i] * window[i], 0.0))
            .collect();
        fft.process(&mut buffer);
        for (bin, value) in power.iter_mut().zip(&buffer) {
            // One-sided mean-square contribution of this bin (Parseval with a window).
            *bin += 2.0 * value.norm_sqr() / (FFT_SIZE as f32 * window_power);
        }
        frames += 1;
        start += FFT_HOP;
    }
    if frames > 0 {
        power.iter_mut().for_each(|p| *p /= frames as f32);
    }
    power
}

fn centroid_and_peak(power: &[f32]) -> (f32, f32) {
    let bin_hz = SAMPLE_RATE / FFT_SIZE as f32;
    let total: f32 = power.iter().skip(1).sum();
    let weighted: f32 = power
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, p)| i as f32 * bin_hz * p)
        .sum();
    let centroid = if total > 0.0 { weighted / total } else { 0.0 };
    let (peak_bin, _) =
        power.iter().enumerate().skip(1).fold(
            (1, 0.0f32),
            |best, (i, &p)| if p > best.1 { (i, p) } else { best },
        );
    // Parabolic interpolation on log power for sub-bin frequency.
    let db = |i: usize| 10.0 * power[i].max(1e-20).log10();
    let peak_hz = if peak_bin > 1 && peak_bin + 1 < power.len() {
        let (a, b, c) = (db(peak_bin - 1), db(peak_bin), db(peak_bin + 1));
        let denominator = a - 2.0 * b + c;
        let offset = if denominator.abs() > 1e-9 {
            0.5 * (a - c) / denominator
        } else {
            0.0
        };
        (peak_bin as f32 + offset.clamp(-0.5, 0.5)) * bin_hz
    } else {
        peak_bin as f32 * bin_hz
    };
    (centroid, peak_hz)
}

/// Third-octave band levels in dB from 25 Hz to 20 kHz, relative to a full-scale sine.
fn band_levels(power: &[f32]) -> Vec<f32> {
    let bin_hz = SAMPLE_RATE / FFT_SIZE as f32;
    (BAND_FIRST..=BAND_LAST)
        .map(|k| {
            let centre = 1000.0 * 2.0f32.powf(k as f32 / 3.0);
            let (low, high) = (
                centre / 2.0f32.powf(1.0 / 6.0),
                centre * 2.0f32.powf(1.0 / 6.0),
            );
            let sum: f32 = power
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    let f = *i as f32 * bin_hz;
                    f >= low && f < high
                })
                .map(|(_, p)| *p)
                .sum();
            // A full-scale sine has mean square 0.5; normalise so it reads 0 dB.
            10.0 * (2.0 * sum).max(1e-12).log10()
        })
        .map(|db| db.max(FLOOR_DB))
        .collect()
}

fn to_db_amplitude(amplitude: f32) -> f32 {
    (20.0 * amplitude.max(1e-6).log10()).max(FLOOR_DB)
}

fn round(value: f32) -> f64 {
    (f64::from(value) * 1000.0).round() / 1000.0
}

fn round_all(values: &[f32]) -> Vec<f64> {
    values.iter().map(|&v| round(v)).collect()
}

fn max_of(values: &[f32]) -> f32 {
    values.iter().copied().fold(0.0, f32::max)
}

fn mean_of(values: &[f32]) -> f32 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f32>() / values.len() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::{Differences, Metrics, SAMPLE_RATE, Tolerances, analyse};

    fn stereo_sine(frequency: f32, amplitude: f32, seconds: f32) -> Vec<f32> {
        let frames = (SAMPLE_RATE * seconds) as usize;
        (0..frames)
            .flat_map(|i| {
                let s =
                    amplitude * (core::f32::consts::TAU * frequency * i as f32 / SAMPLE_RATE).sin();
                [s, s]
            })
            .collect()
    }

    #[test]
    fn sine_levels_frequency_and_dc_are_measured_correctly() {
        let m = analyse(&stereo_sine(1_000.0, 0.1, 0.5));
        assert!((m.peak_db - -20.0).abs() < 0.1, "peak {}", m.peak_db);
        assert!(m.rms_left_db.iter().all(|&db| (db - -23.01).abs() < 0.1));
        assert_eq!(m.rms_left_db.len(), 50);
        assert!(m.dc.abs() < 1e-3);
        assert!(
            (m.rms_overall_db - -23.01).abs() < 0.1,
            "overall {}",
            m.rms_overall_db
        );
        assert!(
            m.rms_percentiles_db
                .iter()
                .all(|&db| (db - -23.01).abs() < 0.1)
        );
        assert!((m.peak_hz - 1_000.0).abs() < 5.0, "peak_hz {}", m.peak_hz);
        assert!(
            (m.centroid_hz - 1_000.0).abs() < 50.0,
            "centroid {}",
            m.centroid_hz
        );
        // The 1 kHz third-octave band (index 13) carries the sine: -20 dB amplitude => -20 dB.
        let loudest = m.band_db.iter().cloned().fold(f32::MIN, f32::max);
        assert!((m.band_db[13] - loudest).abs() < 1e-3);
        assert!(
            (m.band_db[13] - -20.0).abs() < 1.0,
            "band {}",
            m.band_db[13]
        );
    }

    #[test]
    fn identical_renders_have_zero_differences() {
        let m = analyse(&stereo_sine(440.0, 0.3, 0.3));
        let d = m.differences(&m);
        assert_eq!(
            d.rms_max_db + d.peak_db + d.dc + d.band_max_db + d.centroid_rel + d.peak_hz_cents,
            0.0
        );
    }

    #[test]
    fn a_gain_change_shows_up_as_the_same_decibels_everywhere() {
        let a = analyse(&stereo_sine(1_000.0, 0.2, 0.3));
        let b = analyse(&stereo_sine(1_000.0, 0.1, 0.3));
        let d: Differences = a.differences(&b);
        assert!((d.rms_max_db - 6.02).abs() < 0.1 && (d.rms_mean_db - 6.02).abs() < 0.1);
        assert!((d.peak_db - 6.02).abs() < 0.1);
        assert!(d.band_max_db < 7.0 && d.band_mean_db > 5.0);
        assert!(d.peak_hz_cents < 1.0);
    }

    #[test]
    fn a_pitch_change_shows_up_in_cents() {
        let a = analyse(&stereo_sine(1_000.0, 0.2, 0.4));
        let b = analyse(&stereo_sine(1_059.463, 0.2, 0.4)); // one semitone up
        let d = a.differences(&b);
        assert!(
            (d.peak_hz_cents - 100.0).abs() < 8.0,
            "cents {}",
            d.peak_hz_cents
        );
    }

    #[test]
    fn tolerances_accept_tiny_changes_and_name_the_violated_limits() {
        let reference = analyse(&stereo_sine(1_000.0, 0.2, 0.3));
        let tiny = analyse(&stereo_sine(1_000.0, 0.2 * 1.001, 0.3)); // +0.009 dB
        assert!(
            reference
                .differences(&tiny)
                .check(&Tolerances::DETERMINISTIC)
                .is_ok()
        );
        let louder = analyse(&stereo_sine(1_000.0, 0.2 * 1.122, 0.3)); // +1 dB
        let error = reference
            .differences(&louder)
            .check(&Tolerances::DETERMINISTIC)
            .unwrap_err();
        assert!(
            error.contains("rms_max_db")
                && error.contains("peak_db")
                && error.contains("rms_overall_db"),
            "{error}"
        );
        // Random mode ignores per-frame curves but still limits overall level.
        let error = reference
            .differences(&louder)
            .check(&Tolerances::RANDOM)
            .unwrap_err();
        assert!(
            !error.contains("rms_max_db") && error.contains("rms_overall_db"),
            "{error}"
        );
    }

    #[test]
    fn json_round_trip_preserves_the_summary_to_rounding() {
        let m = analyse(&stereo_sine(2_000.0, 0.25, 0.2));
        let back = Metrics::from_json(&m.to_json()).expect("parse");
        let d = m.differences(&back);
        assert!(d.rms_max_db < 0.001 && d.band_max_db < 0.001 && d.peak_db < 0.001);
        assert!(d.peak_hz_cents < 0.1);
    }

    #[test]
    fn quiet_curves_below_the_compare_floor_are_ignored() {
        let loud = analyse(&stereo_sine(1_000.0, 0.1, 0.3));
        let silent = analyse(&vec![0.0; (SAMPLE_RATE * 0.3) as usize * 2]);
        assert_eq!(silent.rms_left_db[0], -120.0);
        assert_eq!(silent.differences(&silent).rms_max_db, 0.0);
        assert!(loud.differences(&silent).rms_max_db > 90.0);
    }
}
