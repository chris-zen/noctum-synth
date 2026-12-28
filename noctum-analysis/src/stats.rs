//! Small statistics.

/// Arithmetic mean; 0 when empty.
pub fn mean_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

/// Sample standard deviation (divides by N - 1).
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

/// Normalised autocorrelation at `lag`.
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

/// Least-squares line: `(slope, intercept, residual_rms)`.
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

/// A steady oscillation in a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Modulation {
    pub rate_hz: f32,
    /// Peak deviation from the middle, in the units of the series.
    pub depth: f32,
}

/// The oscillation between 1 and 15 Hz in `values`, sampled every `step_s`, if
/// one of at least `least_depth` explains much of how they move around their
/// trend.
pub fn modulation(values: &[f32], step_s: f32, least_depth: f32) -> Option<Modulation> {
    let duration = values.len() as f32 * step_s;
    if values.len() < 8 {
        return None;
    }
    let times: Vec<f64> = (0..values.len()).map(|index| index as f64).collect();
    let series: Vec<f64> = values.iter().map(|value| f64::from(*value)).collect();
    let (slope, intercept, _) = linear_fit(&times, &series)?;
    let rest: Vec<f64> = series
        .iter()
        .zip(&times)
        .map(|(value, time)| value - slope * time - intercept)
        .collect();
    let variance = rest.iter().map(|value| value * value).sum::<f64>() / rest.len() as f64;
    let (rate_hz, depth) = (10..=150)
        .map(|step| step as f32 * 0.1)
        // Fewer than two cycles could as well be a bend.
        .filter(|hz| hz * duration >= 2.0)
        .map(|hz| {
            let (mut sine, mut cosine) = (0.0f64, 0.0f64);
            for (index, value) in rest.iter().enumerate() {
                let phase = std::f64::consts::TAU * f64::from(hz * step_s) * index as f64;
                sine += value * phase.sin();
                cosine += value * phase.cos();
            }
            let depth = 2.0 * sine.hypot(cosine) / rest.len() as f64;
            (hz, depth as f32)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let explained = f64::from(depth).powi(2) / 2.0 / variance.max(1e-20);
    (depth >= least_depth && explained >= 0.4).then_some(Modulation { rate_hz, depth })
}
