//! Sample buffers and their levels.

/// Mono or stereo audio held in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub sample_rate: u32,
    /// One or two channels of equal length.
    pub channels: Vec<Vec<f32>>,
}

impl Audio {
    pub fn mono_from(sample_rate: u32, samples: Vec<f32>) -> Self {
        Self {
            sample_rate,
            channels: vec![samples],
        }
    }

    pub fn stereo_from(sample_rate: u32, left: Vec<f32>, right: Vec<f32>) -> Self {
        Self {
            sample_rate,
            channels: vec![left, right],
        }
    }

    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn duration_s(&self) -> f64 {
        self.frames() as f64 / f64::from(self.sample_rate)
    }

    pub fn is_stereo(&self) -> bool {
        self.channels.len() == 2
    }

    pub fn left(&self) -> &[f32] {
        self.channels.first().map_or(&[], Vec::as_slice)
    }

    /// The right channel, or the only one.
    pub fn right(&self) -> &[f32] {
        self.channels.last().map_or(&[], Vec::as_slice)
    }

    /// Average of the channels.
    pub fn mono(&self) -> Vec<f32> {
        self.left()
            .iter()
            .zip(self.right())
            .map(|(left, right)| 0.5 * (left + right))
            .collect()
    }

    pub fn peak(&self) -> f32 {
        self.channels
            .iter()
            .flatten()
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }
}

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
