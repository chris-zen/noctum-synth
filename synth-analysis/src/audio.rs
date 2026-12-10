//! Levels of sample buffers.

/// Root mean square of `samples`. Non-finite samples count as silence.
pub fn rms(samples: &[f32]) -> f32 {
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

/// Amplitude in decibels, floored at -180 dB.
pub fn db(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-9).log10()
}
