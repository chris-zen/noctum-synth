//! Pitch over time.

/// One frame of a frequency track.
pub struct FrequencyPoint {
    pub time_secs: f64,
    pub frequency_hz: f64,
}

/// Applies `estimator` to successive windows, keeping the frames it can read.
pub fn frequency_trajectory<E>(
    samples: &[f32],
    sample_rate_hz: f64,
    window_frames: usize,
    hop_frames: usize,
    expected_frequency: Option<f64>,
    estimator: impl Fn(&[f32], f64, Option<f64>) -> Result<f64, E>,
) -> Vec<FrequencyPoint> {
    let mut points = Vec::new();
    if window_frames == 0 || hop_frames == 0 || samples.len() < window_frames {
        return points;
    }
    let mut start = 0usize;
    while start + window_frames <= samples.len() {
        if let Ok(frequency) = estimator(
            &samples[start..start + window_frames],
            sample_rate_hz,
            expected_frequency,
        ) && frequency > 0.0
        {
            points.push(FrequencyPoint {
                time_secs: (start + window_frames / 2) as f64 / sample_rate_hz,
                frequency_hz: frequency,
            });
        }
        start += hop_frames;
    }
    points
}
