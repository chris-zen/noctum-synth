//! Self-oscillation detection against the measured noise floor.
//!
//! A filter ringing on its own noise has a tall, narrow spectral peak too, so
//! an absolute level gate cannot tell a take that oscillates from a very
//! resonant one, and a quiet instrument fails a fixed gate outright. A take
//! counts as oscillating here when its strongest spectral line stands at
//! least [`MIN_PROMINENCE_DB`] above the median spectral floor over the whole
//! take *and* over each quarter of it. Prominence alone is not enough: the
//! median floor of a low-passed spectrum is far below any resonant peak, so
//! filtered noise clears 20 dB too. A take must also keep at least
//! [`MIN_LINE_POWER_FRACTION`] of its power inside the line and hold a steady
//! block RMS (coefficient of variation at most [`MAX_RMS_BLOCK_CV`]); narrow-band
//! noise has a Rayleigh envelope with a coefficient near 0.5, a sine near zero.

use serde_json::{Value, json};

use crate::extraction::analysis;

pub const LINE_SEGMENT_FRAMES: usize = 65_536;
pub const MIN_PROMINENCE_DB: f64 = 20.0;
pub const MIN_LINE_POWER_FRACTION: f64 = 0.5;
pub const MAX_RMS_BLOCK_CV: f64 = 0.15;
const QUARTERS: usize = 4;
const LINE_MIN_HZ: f64 = 30.0;
const LINE_MAX_FRACTION_OF_RATE: f64 = 0.45;
/// Bins either side of the line excluded from the floor estimate.
const FLOOR_EXCLUDE_BINS: usize = 32;
/// Bins either side of the full-take line searched in each quarter.
const QUARTER_SEARCH_BINS: usize = 3;
const BLOCK_SECS: f64 = 0.05;
/// Bins either side of the line counted as the line itself.
const LINE_FRACTION_BINS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct LineReport {
    pub frequency_hz: f64,
    pub line_power_db: f64,
    pub noise_floor_db: f64,
    pub prominence_db: f64,
    pub min_quarter_prominence_db: Option<f64>,
    pub line_width_hz: f64,
    /// Share of the take's spectral power within a few bins of the line.
    pub line_power_fraction: f64,
    pub bin_hz: f64,
    pub rms_block_cv: Option<f64>,
}

impl LineReport {
    pub fn persistent(&self) -> bool {
        self.min_quarter_prominence_db
            .is_some_and(|value| value >= MIN_PROMINENCE_DB)
    }

    pub fn steady(&self) -> bool {
        self.line_power_fraction >= MIN_LINE_POWER_FRACTION
            && self.rms_block_cv.is_some_and(|cv| cv <= MAX_RMS_BLOCK_CV)
    }

    pub fn self_oscillating(&self) -> bool {
        self.prominence_db >= MIN_PROMINENCE_DB && self.persistent() && self.steady()
    }

    pub fn to_json(&self) -> Value {
        json!({
            "method": "spectral_line_over_median_floor_v1",
            "min_prominence_db": MIN_PROMINENCE_DB,
            "min_line_power_fraction": MIN_LINE_POWER_FRACTION,
            "max_rms_block_cv": MAX_RMS_BLOCK_CV,
            "segment_frames": LINE_SEGMENT_FRAMES,
            "bin_hz": self.bin_hz,
            "frequency_hz": self.frequency_hz,
            "line_power_db": self.line_power_db,
            "noise_floor_db": self.noise_floor_db,
            "prominence_db": self.prominence_db,
            "min_quarter_prominence_db": self.min_quarter_prominence_db,
            "line_width_hz": self.line_width_hz,
            "line_power_fraction": self.line_power_fraction,
            "rms_block_cv": self.rms_block_cv,
            "self_oscillating": self.self_oscillating(),
        })
    }
}

/// Strongest spectral line of a take, with its noise floor and persistence.
/// `None` when the take is shorter than one analysis segment or silent.
pub fn detect_line(samples: &[f32], sample_rate_hz: f64) -> Option<LineReport> {
    let spectrum =
        analysis::welch_power_spectrum(samples, sample_rate_hz, LINE_SEGMENT_FRAMES, 0.5)?;
    let (low, high) = search_range(&spectrum);
    let peak_bin = (low..=high).max_by(|a, b| spectrum.power[*a].total_cmp(&spectrum.power[*b]))?;
    let peak_power = spectrum.power[peak_bin];
    if peak_power <= 0.0 {
        return None;
    }
    let floor = floor_power(&spectrum, low, high, peak_bin)?;
    let frequency_hz = interpolate_peak(&spectrum.power, peak_bin) * spectrum.bin_hz;
    let half = peak_power * 0.5;
    let lower = (low..peak_bin)
        .rev()
        .find(|bin| spectrum.power[*bin] < half)
        .unwrap_or(low);
    let upper = (peak_bin..=high)
        .find(|bin| spectrum.power[*bin] < half)
        .unwrap_or(high);

    let quarter_len = samples.len() / QUARTERS;
    let quarter_prominences = (quarter_len >= LINE_SEGMENT_FRAMES)
        .then(|| {
            samples
                .chunks_exact(quarter_len)
                .take(QUARTERS)
                .map(|quarter| quarter_prominence(quarter, sample_rate_hz, peak_bin))
                .collect::<Option<Vec<_>>>()
        })
        .flatten();
    let min_quarter_prominence_db = quarter_prominences
        .and_then(|values| values.into_iter().reduce(f64::min))
        .filter(|value| value.is_finite());

    Some(LineReport {
        frequency_hz,
        line_power_db: db(peak_power),
        noise_floor_db: db(floor),
        prominence_db: db(peak_power / floor),
        min_quarter_prominence_db,
        line_width_hz: (upper.saturating_sub(lower)) as f64 * spectrum.bin_hz,
        line_power_fraction: line_fraction(&spectrum, peak_bin),
        bin_hz: spectrum.bin_hz,
        rms_block_cv: rms_block_cv(samples, sample_rate_hz),
    })
}

fn search_range(spectrum: &analysis::WelchSpectrum) -> (usize, usize) {
    let low = (LINE_MIN_HZ / spectrum.bin_hz).ceil() as usize;
    // Bin `len - 1` is Nyquist, i.e. half the sample rate.
    let high =
        (2.0 * LINE_MAX_FRACTION_OF_RATE * (spectrum.power.len() - 1) as f64).floor() as usize;
    (low.max(1), high.min(spectrum.power.len() - 2))
}

fn line_fraction(spectrum: &analysis::WelchSpectrum, peak_bin: usize) -> f64 {
    let total = spectrum.power.iter().skip(1).sum::<f64>();
    let start = peak_bin.saturating_sub(LINE_FRACTION_BINS).max(1);
    let end = (peak_bin + LINE_FRACTION_BINS).min(spectrum.power.len() - 1);
    if total > 0.0 {
        spectrum.power[start..=end].iter().sum::<f64>() / total
    } else {
        0.0
    }
}

fn floor_power(
    spectrum: &analysis::WelchSpectrum,
    low: usize,
    high: usize,
    peak_bin: usize,
) -> Option<f64> {
    let mut values = (low..=high)
        .filter(|bin| bin.abs_diff(peak_bin) > FLOOR_EXCLUDE_BINS)
        .map(|bin| spectrum.power[bin])
        .collect::<Vec<_>>();
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let median = values[values.len() / 2];
    (median > 0.0).then_some(median)
}

/// Peak position in bins, refined by a parabola through the log powers of the
/// peak bin and its neighbours.
fn interpolate_peak(power: &[f64], bin: usize) -> f64 {
    let (a, b, c) = (power[bin - 1], power[bin], power[bin + 1]);
    if a <= 0.0 || b <= 0.0 || c <= 0.0 {
        return bin as f64;
    }
    let (a, b, c) = (a.ln(), b.ln(), c.ln());
    let denominator = a - 2.0 * b + c;
    if denominator >= 0.0 {
        return bin as f64;
    }
    bin as f64 + (0.5 * (a - c) / denominator).clamp(-0.5, 0.5)
}

fn quarter_prominence(quarter: &[f32], sample_rate_hz: f64, peak_bin: usize) -> Option<f64> {
    let spectrum =
        analysis::welch_power_spectrum(quarter, sample_rate_hz, LINE_SEGMENT_FRAMES, 0.5)?;
    let (low, high) = search_range(&spectrum);
    let start = peak_bin.saturating_sub(QUARTER_SEARCH_BINS).max(low);
    let end = (peak_bin + QUARTER_SEARCH_BINS).min(high);
    let line = (start..=end)
        .map(|bin| spectrum.power[bin])
        .reduce(f64::max)?;
    let line_bin = (start..=end).find(|bin| spectrum.power[*bin] == line)?;
    let floor = floor_power(&spectrum, low, high, line_bin)?;
    (line > 0.0).then(|| db(line / floor))
}

fn rms_block_cv(samples: &[f32], sample_rate_hz: f64) -> Option<f64> {
    let block = (BLOCK_SECS * sample_rate_hz) as usize;
    if block == 0 || samples.len() < block * 2 {
        return None;
    }
    let values = samples
        .chunks_exact(block)
        .map(analysis::rms_f64)
        .collect::<Vec<_>>();
    let mean = analysis::mean_f64(&values);
    (mean > 0.0).then(|| analysis::std_f64(&values) / mean)
}

fn db(power: f64) -> f64 {
    10.0 * power.log10()
}

#[cfg(test)]
mod tests {
    use super::{MIN_PROMINENCE_DB, detect_line};

    const RATE: f64 = 96_000.0;

    fn noise(len: usize, amplitude: f32, seed: u64) -> Vec<f32> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                ((state >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 2.0 * amplitude
            })
            .collect()
    }

    fn tone(frequency: f64, amplitude: f64, len: usize) -> Vec<f32> {
        (0..len)
            .map(|index| {
                (amplitude * (2.0 * std::f64::consts::PI * frequency * index as f64 / RATE).sin())
                    as f32
            })
            .collect()
    }

    fn mix(left: &[f32], right: &[f32]) -> Vec<f32> {
        left.iter().zip(right).map(|(a, b)| a + b).collect()
    }

    #[test]
    fn a_quiet_tone_over_quieter_noise_is_found_by_prominence_not_level() {
        // -70 dBFS tone: far below a -80 dBFS style absolute gate would allow
        // if the floor were any higher, yet clear of the measured floor.
        let samples = mix(&tone(160.37, 3e-4, 768_000), &noise(768_000, 1e-6, 7));
        let report = detect_line(&samples, RATE).unwrap();
        assert!(report.self_oscillating(), "{report:?}");
        assert!((report.frequency_hz - 160.37).abs() < 0.05, "{report:?}");
        assert!(report.prominence_db > 40.0);
        assert!(report.rms_block_cv.unwrap() < 0.1);
    }

    #[test]
    fn frequency_is_interpolated_below_bin_resolution() {
        for target in [641.234, 2_612.907] {
            let samples = mix(&tone(target, 0.1, 768_000), &noise(768_000, 1e-4, 3));
            let report = detect_line(&samples, RATE).unwrap();
            assert!(report.bin_hz > 1.4);
            assert!(
                (report.frequency_hz - target).abs() < 0.1,
                "{target}: {report:?}"
            );
        }
    }

    #[test]
    fn narrow_band_noise_is_tall_and_persistent_but_not_oscillation() {
        // Q = 200 resonance at 640 Hz driven by white noise: a very narrow,
        // very tall peak whose amplitude still wanders like noise.
        let omega = 2.0 * std::f64::consts::PI * 640.0 / RATE;
        let alpha = omega.sin() / 400.0;
        let (b0, a0, a1, a2) = (alpha, 1.0 + alpha, -2.0 * omega.cos(), 1.0 - alpha);
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        let samples = noise(768_000, 0.1, 9)
            .into_iter()
            .map(|sample| {
                let x0 = f64::from(sample);
                let y0 = (b0 * (x0 - x2) - a1 * y1 - a2 * y2) / a0;
                (x2, x1, y2, y1) = (x1, x0, y1, y0);
                y0 as f32
            })
            .collect::<Vec<_>>();
        let report = detect_line(&samples, RATE).unwrap();
        assert!(report.prominence_db > MIN_PROMINENCE_DB, "{report:?}");
        assert!(report.persistent(), "{report:?}");
        assert!(!report.self_oscillating(), "{report:?}");
    }

    #[test]
    fn plain_noise_does_not_oscillate() {
        let report = detect_line(&noise(768_000, 0.1, 11), RATE).unwrap();
        assert!(report.prominence_db < MIN_PROMINENCE_DB, "{report:?}");
        assert!(!report.self_oscillating());
    }

    #[test]
    fn a_tone_present_in_only_part_of_the_take_is_not_persistent() {
        let mut samples = noise(768_000, 1e-4, 5);
        let burst = tone(640.0, 0.2, 200_000);
        for (target, value) in samples[..200_000].iter_mut().zip(burst) {
            *target += value;
        }
        let report = detect_line(&samples, RATE).unwrap();
        assert!(!report.persistent(), "{report:?}");
        assert!(!report.self_oscillating());
    }

    #[test]
    fn silence_and_short_takes_report_nothing() {
        assert!(detect_line(&vec![0.0; 768_000], RATE).is_none());
        assert!(detect_line(&tone(440.0, 0.1, 1_000), RATE).is_none());
    }
}
