//! How far one sound is from another, and in which ways.
//!
//! Both sides are [`Features`] measured from the same note list. A distance of 1
//! on any aspect is meant to be a difference a listener notices without trying;
//! the score condenses the distances and is only meaningful against the same
//! reference.

mod distance;
pub mod observation;

use crate::{
    compare::{
        distance::distances,
        observation::{Difference, Quality, differences},
    },
    features::{Features, NoteFeatures},
};

/// At most this many differences are reported.
pub const MAX_DIFFERENCES: usize = 5;
/// A candidate this much quieter than the reference counts as silent.
const SILENT_BELOW_REFERENCE_DB: f32 = 50.0;
const SILENT_DB: f32 = -80.0;
/// Distance at which the score has fallen to 100/e.
const SCORE_SCALE: f32 = 2.8;
/// One aspect cannot count as worse than this.
const WORST: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aspect {
    Pitch,
    Envelope,
    Harmonics,
    Timbre,
    BrightnessMotion,
    Noise,
    Width,
}

impl Aspect {
    pub fn key(self) -> &'static str {
        match self {
            Self::Pitch => "pitch",
            Self::Envelope => "envelope",
            Self::Harmonics => "harmonics",
            Self::Timbre => "spectrum",
            Self::BrightnessMotion => "brightness_motion",
            Self::Noise => "noise",
            Self::Width => "width",
        }
    }

    /// How much the aspect counts in the score.
    fn weight(self) -> f32 {
        match self {
            Self::Timbre => 2.0,
            Self::Envelope | Self::Harmonics => 1.5,
            Self::Pitch | Self::BrightnessMotion => 1.0,
            Self::Noise | Self::Width => 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// How far the reference is tuned from A = 440 Hz. The candidate is not
    /// expected to follow it.
    pub tuning_cents: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// 0..100; 100 is indistinguishable by these measurements.
    pub score: f32,
    /// `None` where the aspect could not be compared.
    pub distances: Vec<(Aspect, Option<f32>)>,
    /// The most audible differences first.
    pub differences: Vec<Difference>,
    pub notes_compared: usize,
}

/// Compares `candidate` with `reference`, note by note.
pub fn compare(reference: &Features, candidate: &Features, options: Options) -> Comparison {
    let pairs = pair_notes(reference, candidate);
    let silent = candidate.level_db < SILENT_DB
        || candidate.level_db < reference.level_db - SILENT_BELOW_REFERENCE_DB;
    if silent || pairs.is_empty() {
        return Comparison {
            score: 0.0,
            distances: Vec::new(),
            differences: vec![Difference {
                quality: Quality::Silent,
                reference: reference.level_db,
                candidate: candidate.level_db,
                amount: -WORST,
            }],
            notes_compared: 0,
        };
    }
    let distances: Vec<(Aspect, Option<f32>)> = distances(&pairs, reference, candidate, options)
        .into_iter()
        .map(|(aspect, distance)| (aspect, distance.map(|distance| distance.min(WORST))))
        .collect();
    let mut differences = differences(&pairs, reference, candidate, options);
    differences.sort_by(|a, b| b.amount.abs().total_cmp(&a.amount.abs()));
    differences.truncate(MAX_DIFFERENCES);
    Comparison {
        score: score(&distances),
        distances,
        differences,
        notes_compared: pairs.len(),
    }
}

/// Notes measured on both sides, matched by when they start.
fn pair_notes<'a>(
    reference: &'a Features,
    candidate: &'a Features,
) -> Vec<(&'a NoteFeatures, &'a NoteFeatures)> {
    reference
        .notes
        .iter()
        .filter_map(|wanted| {
            candidate
                .notes
                .iter()
                .find(|note| (note.note.start_s - wanted.note.start_s).abs() < 1e-3)
                .map(|found| (wanted, found))
        })
        .collect()
}

/// A root mean square, so that one aspect far off is not hidden by the others.
fn score(distances: &[(Aspect, Option<f32>)]) -> f32 {
    let (mut sum, mut weights) = (0.0, 0.0);
    for (aspect, distance) in distances {
        if let Some(distance) = distance {
            sum += aspect.weight() * distance * distance;
            weights += aspect.weight();
        }
    }
    100.0 * (-(sum / f32::max(weights, 1e-6)).sqrt() / SCORE_SCALE).exp()
}
