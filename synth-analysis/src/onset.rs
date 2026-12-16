//! Level over time and where new notes begin.

use crate::{
    audio::{db, rms},
    stft::Stft,
};

/// Window and hop of the spectral change measure.
const FLUX_WINDOW: usize = 1_024;
const FLUX_HOP: usize = 256;
/// How strongly quiet partials are lifted before differencing.
const COMPRESSION: f32 = 100.0;
/// A peak must stand this far above its surroundings, as a share of the largest.
const PEAK_MARGIN: f32 = 0.08;
const PEAK_REACH_S: f32 = 0.03;
const MEDIAN_REACH_S: f32 = 0.1;
/// Shortest time between two onsets.
const MIN_GAP_S: f32 = 0.05;

/// RMS level in dB of the `window_s` around each multiple of `hop_s`.
pub fn level_curve(samples: &[f32], sample_rate: u32, window_s: f32, hop_s: f32) -> Vec<f32> {
    let rate = sample_rate as f32;
    let half = ((window_s * rate) as usize / 2).max(1);
    let hop = ((hop_s * rate) as usize).max(1);
    (0..samples.len().div_ceil(hop))
        .map(|index| {
            let centre = index * hop;
            let first = centre.saturating_sub(half);
            let last = (centre + half).min(samples.len());
            db(rms(&samples[first..last]))
        })
        .collect()
}

/// Times in seconds where the spectrum gains something new.
pub fn spectral_onsets(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    let stft = Stft::forward(samples, FLUX_WINDOW, FLUX_HOP);
    let magnitudes = stft.magnitudes();
    let loudest = magnitudes.values.iter().copied().fold(0.0, f32::max);
    if loudest <= 0.0 {
        return Vec::new();
    }
    let compressed: Vec<f32> = magnitudes
        .values
        .iter()
        .map(|value| (1.0 + COMPRESSION * value / loudest).ln())
        .collect();
    let bins = magnitudes.bins;
    let flux: Vec<f32> = (0..magnitudes.frames)
        .map(|frame| {
            let now = &compressed[frame * bins..(frame + 1) * bins];
            // Before the first frame there is silence.
            let before = frame
                .checked_sub(1)
                .map(|previous| &compressed[previous * bins..frame * bins]);
            now.iter()
                .enumerate()
                .map(|(bin, value)| (value - before.map_or(0.0, |before| before[bin])).max(0.0))
                .sum()
        })
        .collect();
    let hop_s = FLUX_HOP as f32 / sample_rate as f32;
    // Windows that run past the end see it as a click, not as a note.
    let whole = samples.len().saturating_sub(FLUX_WINDOW / 2) / FLUX_HOP + 1;
    pick_peaks(&flux[..whole.min(flux.len())], hop_s)
}

fn pick_peaks(flux: &[f32], hop_s: f32) -> Vec<f32> {
    let largest = flux.iter().copied().fold(0.0, f32::max);
    let reach = (PEAK_REACH_S / hop_s) as usize;
    let median_reach = (MEDIAN_REACH_S / hop_s) as usize;
    let mut times: Vec<f32> = Vec::new();
    for (frame, value) in flux.iter().enumerate() {
        let around = &flux[frame.saturating_sub(reach)..(frame + reach + 1).min(flux.len())];
        let wide =
            &flux[frame.saturating_sub(median_reach)..(frame + median_reach + 1).min(flux.len())];
        let mut sorted = wide.to_vec();
        sorted.sort_by(f32::total_cmp);
        let median = sorted[sorted.len() / 2];
        let time = frame as f32 * hop_s;
        let is_peak = around.iter().all(|other| other <= value)
            && *value > median + PEAK_MARGIN * largest
            && times.last().is_none_or(|last| time - last >= MIN_GAP_S);
        if is_peak {
            times.push(time);
        }
    }
    times
}

#[cfg(test)]
mod tests {
    use crate::onset::{level_curve, spectral_onsets};

    #[test]
    fn a_change_of_note_without_a_gap_is_an_onset() {
        let samples: Vec<f32> = (0..48_000)
            .map(|index| {
                let hz = if index < 24_000 { 220.0 } else { 330.0 };
                let gate = if index < 4_800 { 0.0 } else { 0.5 };
                gate * (std::f32::consts::TAU * hz * index as f32 / 48_000.0).sin()
            })
            .collect();
        let onsets = spectral_onsets(&samples, 48_000);
        assert_eq!(onsets.len(), 2, "{onsets:?}");
        assert!((onsets[0] - 0.1).abs() < 0.015, "{onsets:?}");
        assert!((onsets[1] - 0.5).abs() < 0.015, "{onsets:?}");
    }

    #[test]
    fn the_level_curve_reads_a_steady_tone() {
        let samples: Vec<f32> = (0..4_800)
            .map(|index| 0.5 * (std::f32::consts::TAU * index as f32 / 48.0).sin())
            .collect();
        let curve = level_curve(&samples, 48_000, 0.02, 0.002);
        assert_eq!(curve.len(), 50);
        assert!((curve[25] + 9.03).abs() < 0.05, "{}", curve[25]);
    }
}
