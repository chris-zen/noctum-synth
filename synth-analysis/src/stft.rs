//! Short-time Fourier transform and its inverse.

use rustfft::{FftPlanner, num_complex::Complex32};

use crate::spectrum::hann_periodic;

/// Values per time frame and frequency bin.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub frames: usize,
    pub bins: usize,
    /// Frame after frame, `bins` values each.
    pub values: Vec<f32>,
}

impl Grid {
    pub fn filled(frames: usize, bins: usize, value: f32) -> Self {
        Self {
            frames,
            bins,
            values: vec![value; frames * bins],
        }
    }

    pub fn frame(&self, frame: usize) -> &[f32] {
        &self.values[frame * self.bins..(frame + 1) * self.bins]
    }

    pub fn frame_mut(&mut self, frame: usize) -> &mut [f32] {
        &mut self.values[frame * self.bins..(frame + 1) * self.bins]
    }

    /// Multiplies cell by cell with a grid of the same shape.
    pub fn multiply(&mut self, other: &Grid) {
        for (value, factor) in self.values.iter_mut().zip(&other.values) {
            *value *= factor;
        }
    }
}

/// Hann-windowed frames of a signal. Frame `t` is centred on sample `t * hop`.
#[derive(Debug, Clone)]
pub struct Stft {
    pub size: usize,
    pub hop: usize,
    /// Length of the signal in samples.
    pub len: usize,
    pub frames: usize,
    pub bins: usize,
    data: Vec<Complex32>,
}

impl Stft {
    /// Transforms `samples` with windows of `size` every `hop` samples. `hop`
    /// must be at most a quarter of `size` for [`Stft::inverse`] to be exact.
    pub fn forward(samples: &[f32], size: usize, hop: usize) -> Self {
        let bins = size / 2 + 1;
        let frames = samples.len() / hop + 1;
        let window = hann_periodic(size);
        let fft = FftPlanner::new().plan_fft_forward(size);
        let mut buffer = vec![Complex32::default(); size];
        let mut data = Vec::with_capacity(frames * bins);
        for frame in 0..frames {
            let start = (frame * hop) as isize - (size / 2) as isize;
            for (offset, (slot, weight)) in buffer.iter_mut().zip(&window).enumerate() {
                let sample = usize::try_from(start + offset as isize)
                    .ok()
                    .and_then(|index| samples.get(index))
                    .copied()
                    .unwrap_or(0.0);
                *slot = Complex32::new(sample * weight, 0.0);
            }
            fft.process(&mut buffer);
            data.extend_from_slice(&buffer[..bins]);
        }
        Self {
            size,
            hop,
            len: samples.len(),
            frames,
            bins,
            data,
        }
    }

    pub fn frame(&self, frame: usize) -> &[Complex32] {
        &self.data[frame * self.bins..(frame + 1) * self.bins]
    }

    pub fn magnitudes(&self) -> Grid {
        Grid {
            frames: self.frames,
            bins: self.bins,
            values: self.data.iter().map(|value| value.norm()).collect(),
        }
    }

    /// Scales every cell by the matching value of `mask`.
    pub fn masked(&self, mask: &Grid) -> Self {
        let mut out = self.clone();
        for (value, factor) in out.data.iter_mut().zip(&mask.values) {
            *value *= factor;
        }
        out
    }

    /// Back to samples by weighted overlap-add.
    pub fn inverse(&self) -> Vec<f32> {
        let size = self.size;
        let window = hann_periodic(size);
        let fft = FftPlanner::new().plan_fft_inverse(size);
        let mut buffer = vec![Complex32::default(); size];
        let mut out = vec![0.0f32; self.len];
        let mut weights = vec![0.0f32; self.len];
        for frame in 0..self.frames {
            buffer[..self.bins].copy_from_slice(self.frame(frame));
            for bin in self.bins..size {
                buffer[bin] = buffer[size - bin].conj();
            }
            fft.process(&mut buffer);
            let start = (frame * self.hop) as isize - (size / 2) as isize;
            for (offset, (value, weight)) in buffer.iter().zip(&window).enumerate() {
                if let Ok(index) = usize::try_from(start + offset as isize)
                    && index < out.len()
                {
                    out[index] += value.re / size as f32 * weight;
                    weights[index] += weight * weight;
                }
            }
        }
        for (sample, weight) in out.iter_mut().zip(weights) {
            if weight > 1e-6 {
                *sample /= weight;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::stft::Stft;

    #[test]
    fn inverse_restores_the_signal() {
        let samples: Vec<f32> = (0..10_000)
            .map(|index| (index as f32 * 0.07).sin() * 0.5 + (index % 97) as f32 * 0.002)
            .collect();
        let restored = Stft::forward(&samples, 1_024, 256).inverse();
        assert_eq!(restored.len(), samples.len());
        for (restored, sample) in restored.iter().zip(&samples) {
            assert!((restored - sample).abs() < 1e-4);
        }
    }
}
