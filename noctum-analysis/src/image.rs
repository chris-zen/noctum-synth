//! Pictures of audio.

use rustfft::{FftPlanner, num_complex::Complex32};

use crate::{
    audio::{db, rms},
    spectrum::hann_periodic,
};

/// Spectrogram image size.
const SPECTROGRAM_WIDTH: usize = 480;
const SPECTROGRAM_HEIGHT: usize = 240;
const SPECTROGRAM_FFT: usize = 2048;
const SPECTROGRAM_MIN_HZ: f32 = 30.0;
const SPECTROGRAM_FLOOR_DB: f32 = -90.0;

/// Brightness of the difference panel reaches full at this many dB.
const DIFFERENCE_RANGE_DB: f32 = 30.0;
/// Cells quieter than this in both sounds are left dark in the difference.
const DIFFERENCE_FLOOR_DB: f32 = -70.0;
/// Rows of grey between the panels of a comparison.
const PANEL_GAP: usize = 4;

/// Log-frequency spectrogram as an RGB PNG.
pub fn spectrogram_png(mono: &[f32], rate: f32) -> Option<Vec<u8>> {
    let (columns, levels) = spectrogram_levels(mono, rate)?;
    let pixels: Vec<u8> = levels.into_iter().flat_map(level_colour).collect();
    encode(&pixels, columns, SPECTROGRAM_HEIGHT)
}

/// Three spectrograms stacked: the reference, the candidate at the same loudness,
/// and where they differ (red where the candidate has more, blue where it has
/// less). Both are cut to the shorter length.
pub fn comparison_png(reference: &[f32], candidate: &[f32], rate: f32) -> Option<Vec<u8>> {
    let length = reference.len().min(candidate.len());
    let (reference, candidate) = (&reference[..length], &candidate[..length]);
    let level = rms(candidate);
    let gain = if level > 0.0 {
        rms(reference) / level
    } else {
        1.0
    };
    let matched: Vec<f32> = candidate.iter().map(|sample| sample * gain).collect();
    let (columns, first) = spectrogram_levels(reference, rate)?;
    let (_, second) = spectrogram_levels(&matched, rate)?;
    let gap = [90u8; 3].repeat(columns * PANEL_GAP);
    let mut pixels: Vec<u8> = first.iter().copied().flat_map(level_colour).collect();
    pixels.extend_from_slice(&gap);
    pixels.extend(second.iter().copied().flat_map(level_colour));
    pixels.extend_from_slice(&gap);
    pixels.extend(
        first
            .iter()
            .zip(&second)
            .flat_map(|(reference, candidate)| {
                if reference.max(*candidate) < DIFFERENCE_FLOOR_DB {
                    return [0; 3];
                }
                let difference = (candidate - reference) / DIFFERENCE_RANGE_DB;
                let strength = (difference.abs().min(1.0) * 255.0) as u8;
                if difference > 0.0 {
                    [strength, 0, 0]
                } else {
                    [0, strength / 3, strength]
                }
            }),
    );
    encode(&pixels, columns, 3 * SPECTROGRAM_HEIGHT + 2 * PANEL_GAP)
}

/// Level in dB of each cell, top row first, and the number of columns.
fn spectrogram_levels(mono: &[f32], rate: f32) -> Option<(usize, Vec<f32>)> {
    if mono.len() < SPECTROGRAM_FFT {
        return None;
    }
    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(SPECTROGRAM_FFT);
    let window = hann_periodic(SPECTROGRAM_FFT);
    let max_start = mono.len() - SPECTROGRAM_FFT;
    let columns = SPECTROGRAM_WIDTH.min(max_start / 64 + 1);
    let nyquist = rate / 2.0;
    let max_hz = nyquist.min(20_000.0);
    let bin_hz = rate / SPECTROGRAM_FFT as f32;
    let mut levels = vec![SPECTROGRAM_FLOOR_DB; columns * SPECTROGRAM_HEIGHT];
    let mut buffer = vec![Complex32::default(); SPECTROGRAM_FFT];
    for column in 0..columns {
        let start = if columns > 1 {
            column * max_start / (columns - 1)
        } else {
            0
        };
        for (slot, (sample, weight)) in buffer
            .iter_mut()
            .zip(mono[start..start + SPECTROGRAM_FFT].iter().zip(&window))
        {
            *slot = Complex32::new(sample * weight, 0.0);
        }
        fft.process(&mut buffer);
        let scale = 2.0 / window.iter().sum::<f32>();
        for row in 0..SPECTROGRAM_HEIGHT {
            let low = log_frequency(row, max_hz);
            let high = log_frequency(row + 1, max_hz);
            let low_bin = ((low / bin_hz) as usize).max(1);
            let high_bin = ((high / bin_hz) as usize)
                .max(low_bin + 1)
                .min(SPECTROGRAM_FFT / 2);
            let magnitude = buffer[low_bin..high_bin]
                .iter()
                .map(|value| value.norm())
                .fold(0.0f32, f32::max)
                * scale;
            let image_row = SPECTROGRAM_HEIGHT - 1 - row;
            levels[image_row * columns + column] = db(magnitude).max(SPECTROGRAM_FLOOR_DB);
        }
    }
    Some((columns, levels))
}

fn level_colour(level: f32) -> [u8; 3] {
    heat(1.0 - level / SPECTROGRAM_FLOOR_DB)
}

fn encode(pixels: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(pixels).ok()?;
    }
    Some(png_bytes)
}

/// Lower edge of spectrogram row `row`, spaced logarithmically from 30 Hz.
fn log_frequency(row: usize, max_hz: f32) -> f32 {
    let fraction = row as f32 / SPECTROGRAM_HEIGHT as f32;
    SPECTROGRAM_MIN_HZ * (max_hz / SPECTROGRAM_MIN_HZ).powf(fraction)
}

/// Dark-to-bright colour ramp for 0..1.
fn heat(value: f32) -> [u8; 3] {
    let value = value.clamp(0.0, 1.0);
    let red = (value * 3.0).clamp(0.0, 1.0);
    let green = (value * 3.0 - 1.0).clamp(0.0, 1.0);
    let blue = (value * 3.0 - 2.0)
        .clamp(0.0, 1.0)
        .max(0.25 * (1.0 - value * 3.0).max(0.0));
    [
        (red * 255.0) as u8,
        (green * 255.0) as u8,
        (blue * 255.0) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use crate::image::{comparison_png, spectrogram_png};

    #[test]
    fn spectrogram_is_a_png() {
        let tone: Vec<f32> = (0..48_000)
            .map(|index| (index as f32 * 0.1).sin())
            .collect();
        let png = spectrogram_png(&tone, 48_000.0).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert!(spectrogram_png(&tone[..100], 48_000.0).is_none());
    }

    #[test]
    fn a_comparison_stacks_three_panels() {
        let tone: Vec<f32> = (0..48_000)
            .map(|index| (index as f32 * 0.1).sin())
            .collect();
        let png = comparison_png(&tone, &tone, 48_000.0).unwrap();
        // Height is bytes 20..24 of a PNG.
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 728);
    }
}
