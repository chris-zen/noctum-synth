//! The loudness shape of a note.

use crate::{
    features::NoteSpan,
    onset::level_curve,
    stats::{Modulation, modulation},
};

/// Step of the stored level curve.
pub const CURVE_STEP_S: f32 = 0.005;
/// The curve does not go below this, relative to the note's peak.
pub const CURVE_FLOOR_DB: f32 = -60.0;
/// The attack runs between these levels relative to the peak (10 % and 90 % in
/// amplitude).
const ATTACK_FROM_DB: f32 = -20.0;
const ATTACK_TO_DB: f32 = -0.92;
/// A sustain this far below the peak means the note decayed to it.
const DECAYED_DB: f32 = -3.0;
/// The release is timed to this fall below the level at note-off.
const RELEASE_FALL_DB: f32 = 30.0;
/// Smallest tremolo worth reporting, in dB.
const LEAST_TREMOLO_DB: f32 = 0.8;

#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    /// Level relative to the peak every [`CURVE_STEP_S`] from the note's start.
    pub curve: Vec<f32>,
    /// Points of `curve` during which the key is held.
    pub held_points: usize,
    pub attack_s: f32,
    /// Time from the peak down to the sustain level, if the note decays at all.
    pub decay_s: Option<f32>,
    /// Level late in the held part, relative to the peak.
    pub sustain_db: f32,
    /// Time to fall 30 dB after the key is let go; `None` if the next note or the
    /// end of the audio comes first.
    pub release_s: Option<f32>,
    /// How much audio after the note-off was there to measure the release in.
    pub tail_s: f32,
    /// Times shorter than this cannot be told apart.
    pub resolution_s: f32,
    /// Depth in dB while held.
    pub tremolo: Option<Modulation>,
}

/// Measures the envelope of a note whose fundamental is `hz`.
pub fn envelope(span: &NoteSpan<'_>, hz: f32) -> Envelope {
    // Whole periods, so a steady tone reads as a steady level.
    let period = 1.0 / hz;
    let window_s = (CURVE_STEP_S / period).ceil() * period;
    let levels = level_curve(span.samples, span.rate, window_s, CURVE_STEP_S);
    let held_points = ((span.held as f32 / span.rate as f32 / CURVE_STEP_S) as usize)
        .clamp(1, levels.len().max(1));
    let held = &levels[..held_points.min(levels.len())];
    let (peak_at, peak) = held
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, CURVE_FLOOR_DB));
    let curve: Vec<f32> = levels
        .iter()
        .map(|level| (level - peak).max(CURVE_FLOOR_DB))
        .collect();
    let first_above = |db: f32| curve.iter().position(|level| *level >= db).unwrap_or(0);
    let attack_s =
        first_above(ATTACK_TO_DB).saturating_sub(first_above(ATTACK_FROM_DB)) as f32 * CURVE_STEP_S;

    // The window at the very end of the held part already sees the release.
    let margin = (window_s / CURVE_STEP_S).ceil() as usize;
    let steady_end = held_points
        .saturating_sub(margin)
        .clamp(1, curve.len().max(1));
    let late = &curve[(steady_end * 2 / 3).min(steady_end - 1)..steady_end.min(curve.len())];
    let sustain_db = median(late);
    let decay_s = (sustain_db < DECAYED_DB)
        .then(|| {
            curve[peak_at..]
                .iter()
                .position(|level| *level <= sustain_db + 3.0)
                .map(|offset| offset as f32 * CURVE_STEP_S)
        })
        .flatten();
    let release_s = curve.get(steady_end - 1).and_then(|at_off| {
        let target = (at_off - RELEASE_FALL_DB).max(CURVE_FLOOR_DB + 1.0);
        curve[steady_end.min(curve.len())..]
            .iter()
            .position(|level| *level <= target)
            .map(|offset| (offset as f32 * CURVE_STEP_S - window_s / 2.0).max(0.0))
    });
    let steady = &curve[(peak_at + margin).min(steady_end)..steady_end.min(curve.len())];
    Envelope {
        attack_s,
        decay_s,
        sustain_db,
        release_s,
        tail_s: curve.len().saturating_sub(held_points) as f32 * CURVE_STEP_S,
        resolution_s: window_s.max(CURVE_STEP_S),
        tremolo: modulation(steady, CURVE_STEP_S, LEAST_TREMOLO_DB),
        held_points,
        curve,
    }
}

fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted
        .get(sorted.len() / 2)
        .copied()
        .unwrap_or(CURVE_FLOOR_DB)
}
