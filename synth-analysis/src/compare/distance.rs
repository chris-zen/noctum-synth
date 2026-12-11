//! One number per aspect: how audibly two sounds differ in it.

use crate::{
    compare::{Aspect, Options},
    features::{Features, NoteFeatures, envelope::CURVE_STEP_S, timbre::BRIGHTNESS_STEP_S},
};

/// What counts as one clearly audible step.
pub const PITCH_CENTS: f32 = 10.0;
pub const VIBRATO_CENTS: f32 = 8.0;
pub const TIME_RATIO: f32 = 1.5;
pub const LEVEL_DB: f32 = 3.0;
pub const HARMONIC_DB: f32 = 4.0;
pub const BAND_DB: f32 = 3.0;
pub const SWEEP_SEMITONES: f32 = 3.0;
pub const NOISE_DB: f32 = 6.0;
pub const WIDTH_DB: f32 = 4.0;
pub const TREMOLO_DB: f32 = 1.5;
/// Further apart than this and a different note is heard.
pub const OTHER_NOTE_SEMITONES: f32 = 0.7;
/// Quieter than this is not compared.
const CURVE_FLOOR_DB: f32 = -48.0;
const HARMONIC_FLOOR_DB: f32 = -48.0;
const BAND_FLOOR_DB: f32 = -45.0;
/// A side channel this far under the mid is heard as mono.
pub const MONO_DB: f32 = -30.0;

type Pairs<'a> = [(&'a NoteFeatures, &'a NoteFeatures)];

/// The distance of every aspect, averaged over the notes by their length.
pub fn distances(
    pairs: &Pairs<'_>,
    reference: &Features,
    candidate: &Features,
    options: Options,
) -> Vec<(Aspect, Option<f32>)> {
    let average = |measure: &dyn Fn(&NoteFeatures, &NoteFeatures) -> f32| {
        let (mut sum, mut weights) = (0.0, 0.0);
        for (reference, candidate) in pairs {
            let weight = reference.note.length_s.max(0.05);
            sum += weight * measure(reference, candidate);
            weights += weight;
        }
        Some(sum / weights)
    };
    let width = reference.stereo.map(|wanted| {
        let side = |side_db: f32| side_db.max(MONO_DB);
        let found = candidate
            .stereo
            .map_or(MONO_DB, |stereo| stereo.side_to_mid_db);
        (side(found) - side(wanted.side_to_mid_db)).abs() / WIDTH_DB
    });
    vec![
        (
            Aspect::Pitch,
            average(&|reference, candidate| pitch(reference, candidate, options.tuning_cents)),
        ),
        (Aspect::Envelope, average(&envelope)),
        (Aspect::Harmonics, average(&harmonics)),
        (Aspect::Timbre, average(&bands)),
        (Aspect::BrightnessMotion, average(&brightness_motion)),
        (
            Aspect::Noise,
            average(&|reference, candidate| {
                (candidate.timbre.noise_db - reference.timbre.noise_db).abs() / NOISE_DB
            }),
        ),
        (Aspect::Width, width),
    ]
}

/// Semitones from the pitch the reference means to what the candidate plays.
pub fn pitch_error(reference: &NoteFeatures, candidate: &NoteFeatures, tuning_cents: f32) -> f32 {
    let sounding = |note: &NoteFeatures| note.note.midi.round() + note.pitch.cents / 100.0;
    sounding(candidate) - (sounding(reference) - tuning_cents / 100.0)
}

/// Semitones between the pitches heard, when they are different notes.
pub fn register_error(
    reference: &NoteFeatures,
    candidate: &NoteFeatures,
    tuning_cents: f32,
) -> Option<f32> {
    let heard = |note: &NoteFeatures| {
        note.pitch
            .heard_semitones
            .map(|semitones| note.note.midi.round() + semitones)
    };
    let difference = heard(candidate)? - (heard(reference)? - tuning_cents / 100.0);
    (difference.abs() > OTHER_NOTE_SEMITONES).then_some(difference)
}

/// Release times of both sides. One that outlasts its tail counts as at least
/// the tail.
pub fn release_times(reference: &NoteFeatures, candidate: &NoteFeatures) -> Option<(f32, f32)> {
    let (wanted, found) = (&reference.envelope, &candidate.envelope);
    match (wanted.release_s, found.release_s) {
        (Some(wanted), Some(found)) => Some((wanted, found)),
        (Some(wanted), None) if found.tail_s > wanted => Some((wanted, found.tail_s)),
        (None, Some(found)) if wanted.tail_s > found => Some((wanted.tail_s, found)),
        _ => None,
    }
}

/// How many audible steps apart two times are, signed as candidate minus
/// reference. Times below `floor_s` cannot be told apart.
pub fn time_steps(reference_s: f32, candidate_s: f32, floor_s: f32) -> f32 {
    (candidate_s.max(floor_s) / reference_s.max(floor_s)).ln() / TIME_RATIO.ln()
}

fn pitch(reference: &NoteFeatures, candidate: &NoteFeatures, tuning_cents: f32) -> f32 {
    let tuning = match register_error(reference, candidate, tuning_cents) {
        Some(semitones) => 4.0 + semitones.abs() / 12.0,
        None => {
            let cents = 100.0 * pitch_error(reference, candidate, tuning_cents).abs();
            (cents / PITCH_CENTS).min(4.0)
        }
    };
    let depth = |note: &NoteFeatures| note.pitch.vibrato.map_or(0.0, |vibrato| vibrato.depth);
    tuning + 0.5 * (depth(candidate) - depth(reference)).abs() / VIBRATO_CENTS
}

fn envelope(reference: &NoteFeatures, candidate: &NoteFeatures) -> f32 {
    let (wanted, found) = (&reference.envelope, &candidate.envelope);
    let curve = mean(
        wanted
            .curve
            .iter()
            .zip(&found.curve)
            .map(|(wanted, found)| (found.max(CURVE_FLOOR_DB) - wanted.max(CURVE_FLOOR_DB)).abs()),
    ) / LEVEL_DB;
    let resolution = wanted.resolution_s.max(2.0 * CURVE_STEP_S);
    let mut times = vec![time_steps(wanted.attack_s, found.attack_s, resolution).abs()];
    if let (Some(wanted), Some(found)) = (wanted.decay_s, found.decay_s) {
        times.push(time_steps(wanted, found, 2.0 * resolution).abs());
    }
    if let Some((wanted, found)) = release_times(reference, candidate) {
        times.push(time_steps(wanted, found, 2.0 * resolution).abs());
    }
    let depth = |note: &NoteFeatures| note.envelope.tremolo.map_or(0.0, |tremolo| tremolo.depth);
    0.6 * curve
        + 0.4 * mean(times.into_iter())
        + 0.3 * (depth(candidate) - depth(reference)).abs() / TREMOLO_DB
}

fn harmonics(reference: &NoteFeatures, candidate: &NoteFeatures) -> f32 {
    let slices = reference
        .harmonics
        .levels
        .iter()
        .zip(&candidate.harmonics.levels);
    mean(slices.map(|(wanted, found)| weighted_difference(wanted, found, HARMONIC_FLOOR_DB)))
        / HARMONIC_DB
}

fn bands(reference: &NoteFeatures, candidate: &NoteFeatures) -> f32 {
    weighted_difference(
        &reference.timbre.bands,
        &candidate.timbre.bands,
        BAND_FLOOR_DB,
    ) / BAND_DB
}

/// Mean absolute difference in dB, counting loud entries more than faint ones.
fn weighted_difference(reference: &[f32], candidate: &[f32], floor_db: f32) -> f32 {
    let (mut sum, mut weights) = (0.0, 0.0);
    for (wanted, found) in reference.iter().zip(candidate) {
        let (wanted, found) = (wanted.max(floor_db), found.max(floor_db));
        let weight = (wanted.max(found) - floor_db) / -floor_db;
        sum += weight * (found - wanted).abs();
        weights += weight;
    }
    sum / f32::max(weights, 1e-6)
}

/// How differently brightness moves over the note, whatever its average.
fn brightness_motion(reference: &NoteFeatures, candidate: &NoteFeatures) -> f32 {
    let held = (reference.note.length_s / BRIGHTNESS_STEP_S) as usize;
    let both: Vec<(f32, f32)> = reference
        .timbre
        .brightness
        .iter()
        .zip(&candidate.timbre.brightness)
        .take(held.max(1))
        .filter_map(|(wanted, found)| Some(((*wanted)?, (*found)?)))
        .collect();
    let wanted_mean = mean(both.iter().map(|pair| pair.0));
    let found_mean = mean(both.iter().map(|pair| pair.1));
    mean(
        both.iter()
            .map(|(wanted, found)| ((found - found_mean) - (wanted - wanted_mean)).abs()),
    ) / SWEEP_SEMITONES
}

fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = values.fold((0.0, 0), |(sum, count), value| (sum + value, count + 1));
    sum / count.max(1) as f32
}
