//! Keeping the cells that belong to the harmonics of a known fundamental.

use crate::{pitch::PitchTrack, stft::Grid};

/// Most harmonics followed.
pub const MAX_HARMONICS: usize = 128;
/// Bins kept in full each side of a harmonic, and where the keeping ends. A Hann
/// window spreads a steady partial over two bins each side.
const LOBE_FULL: f32 = 1.5;
const LOBE_END: f32 = 2.5;
/// A harmonic may exceed its steady level by this much before it is capped, so
/// that a drum hit on top of it is not kept.
const STEADY_HEADROOM: f32 = 1.5;
/// Peak-to-floor range over which a harmonic goes from untrusted to trusted.
const UNTRUSTED_SNR_DB: f32 = 6.0;
const TRUSTED_SNR_DB: f32 = 24.0;

/// The mask for a pitched part and how far each of its harmonics can be trusted.
#[derive(Debug, Clone)]
pub struct HarmonicMask {
    pub mask: Grid,
    /// 0..1 per harmonic, the fundamental first: how far it stands above its
    /// surroundings over the pitched frames.
    pub confidence: Vec<f32>,
    /// Mean level of each harmonic's peak over the pitched frames.
    pub level: Vec<f32>,
}

/// Builds the mask for `track` over `magnitudes` (bins `bin_hz` apart).
/// `steady` is the time-median of the same material.
///
/// A window hears a note before the track says it starts and after it says it
/// ends, so each frame also keeps the pitches of `spread` frames around it.
pub fn harmonic_mask(
    magnitudes: &Grid,
    steady: &Grid,
    bin_hz: f32,
    track: &PitchTrack,
    spread: usize,
) -> HarmonicMask {
    let mut mask = Grid::filled(magnitudes.frames, magnitudes.bins, 0.0);
    let mut snr_sum = vec![0.0f32; MAX_HARMONICS];
    let mut level = vec![0.0f32; MAX_HARMONICS];
    let mut count = vec![0usize; MAX_HARMONICS];
    for frame in 0..magnitudes.frames {
        let cells = magnitudes.frame(frame);
        let own = track.hz.get(frame).copied().flatten();
        for hz in pitches_near(track, frame, spread) {
            let spacing = hz / bin_hz;
            for harmonic in 1..=MAX_HARMONICS {
                let centre = spacing * harmonic as f32;
                let first = (centre - LOBE_END).ceil().max(1.0) as usize;
                let last = (centre + LOBE_END).floor() as usize;
                if last + 1 >= cells.len() {
                    break;
                }
                let peak = cells[first..=last].iter().copied().fold(0.0, f32::max);
                if peak <= 0.0 {
                    continue;
                }
                let floor = floor_around(cells, centre, spacing);
                // Spectral subtraction: a harmonic no louder than its surroundings is bleed.
                let clean = (1.0 - (floor / peak).powi(2)).max(0.0);
                let steady = &steady.frame(frame)[first..=last];
                let values = &mut mask.frame_mut(frame)[first..=last];
                for (offset, (value, steady)) in values.iter_mut().zip(steady).enumerate() {
                    let bin = first + offset;
                    let distance = (bin as f32 - centre).abs();
                    let lobe = ((LOBE_END - distance) / (LOBE_END - LOBE_FULL)).clamp(0.0, 1.0);
                    let cap = (STEADY_HEADROOM * steady / cells[bin].max(1e-12)).min(1.0);
                    *value = value.max(lobe * clean * cap);
                }
                if own == Some(hz) {
                    let index = harmonic - 1;
                    snr_sum[index] +=
                        (20.0 * (peak / floor.max(1e-12)).log10()).clamp(0.0, TRUSTED_SNR_DB);
                    level[index] += peak;
                    count[index] += 1;
                }
            }
        }
    }
    let used = count
        .iter()
        .rposition(|count| *count > 0)
        .map_or(0, |last| last + 1);
    let confidence = (0..used)
        .map(|index| {
            let snr = snr_sum[index] / count[index].max(1) as f32;
            ((snr - UNTRUSTED_SNR_DB) / (TRUSTED_SNR_DB - UNTRUSTED_SNR_DB)).clamp(0.0, 1.0)
        })
        .collect();
    let level = (0..used)
        .map(|index| level[index] / count[index].max(1) as f32)
        .collect();
    HarmonicMask {
        mask,
        confidence,
        level,
    }
}

/// The pitch of `frame`, then any clearly different one within `spread` frames.
fn pitches_near(track: &PitchTrack, frame: usize, spread: usize) -> Vec<f32> {
    let at = |frame: usize| track.hz.get(frame).copied().flatten();
    let mut pitches: Vec<f32> = at(frame).into_iter().collect();
    for distance in 1..=spread {
        for other in [frame.checked_sub(distance), Some(frame + distance)] {
            if let Some(hz) = other.and_then(at)
                && pitches
                    .iter()
                    .all(|kept| (hz / kept).log2().abs() > 0.5 / 12.0)
            {
                pitches.push(hz);
            }
        }
    }
    pitches
}

/// Level between this harmonic and its neighbours: the median of the bins that
/// no lobe covers, or the midpoints when the harmonics are too close for that.
fn floor_around(cells: &[f32], centre: f32, spacing: f32) -> f32 {
    let reach = (spacing * 0.5).max(LOBE_END + 1.0);
    let first = (centre - reach).max(1.0) as usize;
    let last = ((centre + reach) as usize).min(cells.len() - 1);
    let mut between: Vec<f32> = (first..=last)
        .filter(|bin| {
            let from_harmonic = ((*bin as f32 / spacing).round() * spacing - *bin as f32).abs();
            from_harmonic > LOBE_END
        })
        .map(|bin| cells[bin])
        .collect();
    if between.is_empty() {
        let midpoint = |offset: f32| {
            let bin = (centre + offset * spacing).round().max(1.0) as usize;
            cells[bin.min(cells.len() - 1)]
        };
        return midpoint(-0.5).min(midpoint(0.5));
    }
    let middle = between.len() / 2;
    *between.select_nth_unstable_by(middle, f32::total_cmp).1
}
