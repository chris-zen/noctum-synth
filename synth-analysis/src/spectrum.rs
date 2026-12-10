//! Windows and spectra.

/// Hann window of period `size`, for overlapping analysis frames.
pub fn hann_periodic(size: usize) -> Vec<f32> {
    (0..size)
        .map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / size as f32).cos())
        .collect()
}
