//! Harmonic/percussive separation by median filtering: steady partials are
//! smooth in time, drum hits are smooth in frequency.

use crate::stft::Grid;

/// Medians of `magnitudes` along time (`frames` long) and along frequency
/// (`bins` wide): the steady part and the transient part. Both lengths are odd.
pub fn median_parts(magnitudes: &Grid, frames: usize, bins: usize) -> (Grid, Grid) {
    let mut steady = Grid::filled(magnitudes.frames, magnitudes.bins, 0.0);
    let mut transient = steady.clone();
    let mut window = Vec::with_capacity(frames.max(bins));
    let mut line = vec![0.0; magnitudes.frames];
    for bin in 0..magnitudes.bins {
        for (frame, value) in line.iter_mut().enumerate() {
            *value = magnitudes.values[frame * magnitudes.bins + bin];
        }
        for frame in 0..magnitudes.frames {
            steady.values[frame * magnitudes.bins + bin] =
                median_around(&line, frame, frames, &mut window);
        }
    }
    for frame in 0..magnitudes.frames {
        let line = magnitudes.frame(frame);
        for (bin, value) in transient.frame_mut(frame).iter_mut().enumerate() {
            *value = median_around(line, bin, bins, &mut window);
        }
    }
    (steady, transient)
}

/// Soft (Wiener) share of the first part in each cell; the rest belongs to the
/// second.
pub fn share(first: &Grid, second: &Grid) -> Grid {
    Grid {
        frames: first.frames,
        bins: first.bins,
        values: first
            .values
            .iter()
            .zip(&second.values)
            .map(|(first, second)| {
                let (first, second) = (first * first, second * second);
                if first + second > 0.0 {
                    first / (first + second)
                } else {
                    0.0
                }
            })
            .collect(),
    }
}

/// Median of the `length` values centred on `at`, repeating the end values.
fn median_around(line: &[f32], at: usize, length: usize, window: &mut Vec<f32>) -> f32 {
    let half = length / 2;
    window.clear();
    window.extend((0..length).map(|offset| {
        let index = (at + offset).saturating_sub(half).min(line.len() - 1);
        line[index]
    }));
    let (_, median, _) = window.select_nth_unstable_by(half, f32::total_cmp);
    *median
}

#[cfg(test)]
mod tests {
    use crate::{
        separate::hpss::{median_parts, share},
        stft::Grid,
    };

    #[test]
    fn a_line_in_time_is_steady_and_a_line_in_frequency_is_not() {
        let mut magnitudes = Grid::filled(40, 40, 0.01);
        for index in 0..40 {
            magnitudes.frame_mut(index)[10] = 1.0;
            magnitudes.frame_mut(20)[index] = 1.0;
        }
        let (steady, transient) = median_parts(&magnitudes, 9, 9);
        let harmonic = share(&steady, &transient);
        assert!(harmonic.frame(5)[10] > 0.99);
        assert!(harmonic.frame(20)[30] < 0.01);
    }
}
