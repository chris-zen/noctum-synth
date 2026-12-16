//! The differences in words a sound designer would use.

use crate::{
    compare::{
        Options,
        distance::{
            LEVEL_DB, MONO_DB, NOISE_DB, PITCH_CENTS, TREMOLO_DB, VIBRATO_CENTS, WIDTH_DB,
            pitch_error, register_error, release_times, time_steps,
        },
    },
    features::{
        Features, NoteFeatures,
        envelope::CURVE_STEP_S,
        timbre::{BRIGHTNESS_STEP_S, band_hz},
    },
};

/// Differences smaller than this many audible steps are not worth reporting.
const WORTH_REPORTING: f32 = 0.7;
/// Edges of the low and high regions of the spectrum.
const LOW_BELOW_HZ: f32 = 200.0;
const HIGH_ABOVE_HZ: f32 = 2_000.0;
/// A region this faint on both sides is not compared.
const FAINT_DB: f32 = -40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Silent,
    Register,
    Tuning,
    Vibrato,
    VibratoRate,
    Attack,
    Decay,
    Sustain,
    Release,
    Brightness,
    Low,
    Mid,
    High,
    Fundamental,
    EvenHarmonics,
    BrightnessFall,
    BrightnessWobble,
    Tremolo,
    Noise,
    Width,
}

impl Quality {
    /// Words for a candidate that has more, and less, than the reference.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Silent => ("silent", "silent"),
            Self::Register => ("higher_note", "lower_note"),
            Self::Tuning => ("sharper", "flatter"),
            Self::Vibrato => ("more_vibrato", "less_vibrato"),
            Self::VibratoRate => ("faster_vibrato", "slower_vibrato"),
            Self::Attack => ("slower_attack", "faster_attack"),
            Self::Decay => ("longer_decay", "shorter_decay"),
            Self::Sustain => ("higher_sustain", "lower_sustain"),
            Self::Release => ("longer_release", "shorter_release"),
            Self::Brightness => ("brighter", "darker"),
            Self::Low => ("more_low", "less_low"),
            Self::Mid => ("more_mid", "less_mid"),
            Self::High => ("more_high", "less_high"),
            Self::Fundamental => ("stronger_fundamental", "weaker_fundamental"),
            Self::EvenHarmonics => ("more_even_harmonics", "fewer_even_harmonics"),
            Self::BrightnessFall => ("brightness_falls_more", "brightness_falls_less"),
            Self::BrightnessWobble => ("more_brightness_wobble", "less_brightness_wobble"),
            Self::Tremolo => ("more_tremolo", "less_tremolo"),
            Self::Noise => ("noisier", "cleaner"),
            Self::Width => ("wider", "narrower"),
        }
    }

    /// Unit of [`Difference::reference`] and [`Difference::candidate`].
    pub fn unit(self) -> &'static str {
        match self {
            Self::Register | Self::BrightnessFall | Self::BrightnessWobble => "semitones",
            Self::Tuning | Self::Vibrato => "cents",
            Self::VibratoRate | Self::Brightness => "Hz",
            Self::Attack | Self::Decay | Self::Release => "s",
            Self::Silent
            | Self::Sustain
            | Self::Low
            | Self::Mid
            | Self::High
            | Self::Fundamental
            | Self::EvenHarmonics
            | Self::Tremolo
            | Self::Noise
            | Self::Width => "dB",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Difference {
    pub quality: Quality,
    pub reference: f32,
    pub candidate: f32,
    /// Size in audible steps; positive when the candidate has more.
    pub amount: f32,
}

impl Difference {
    /// What the candidate is, compared with the reference.
    pub fn word(&self) -> &'static str {
        let (more, less) = self.quality.words();
        if self.amount > 0.0 { more } else { less }
    }
}

/// Every difference worth reporting, in no particular order.
pub fn differences(
    pairs: &[(&NoteFeatures, &NoteFeatures)],
    reference: &Features,
    candidate: &Features,
    options: Options,
) -> Vec<Difference> {
    let mut found = Vec::new();
    pitch_differences(pairs, options.tuning_cents, &mut found);
    envelope_differences(pairs, &mut found);
    spectrum_differences(pairs, &mut found);
    if let Some(wanted) = reference.stereo {
        let wanted = wanted.side_to_mid_db.max(MONO_DB);
        let side = candidate
            .stereo
            .map_or(MONO_DB, |stereo| stereo.side_to_mid_db)
            .max(MONO_DB);
        found.push(Difference {
            quality: Quality::Width,
            reference: wanted,
            candidate: side,
            amount: (side - wanted) / WIDTH_DB,
        });
    }
    found.retain(|difference| difference.amount.abs() >= WORTH_REPORTING);
    found
}

fn pitch_differences(
    pairs: &[(&NoteFeatures, &NoteFeatures)],
    tuning_cents: f32,
    found: &mut Vec<Difference>,
) {
    let register = average(pairs, |reference, candidate| {
        Some((
            0.0,
            register_error(reference, candidate, tuning_cents).unwrap_or(0.0),
        ))
    });
    if let Some((_, semitones)) = register
        && semitones.abs() > 0.5
    {
        found.push(Difference {
            quality: Quality::Register,
            reference: 0.0,
            candidate: semitones,
            amount: semitones.signum() * (4.0 + semitones.abs() / 3.0),
        });
        return;
    }
    let cents = average(pairs, |reference, candidate| {
        Some((0.0, 100.0 * pitch_error(reference, candidate, tuning_cents)))
    });
    push(found, Quality::Tuning, cents, |_, cents| {
        cents / PITCH_CENTS
    });
    let depth = average(pairs, |reference, candidate| {
        let depth = |note: &NoteFeatures| note.pitch.vibrato.map_or(0.0, |vibrato| vibrato.depth);
        Some((depth(reference), depth(candidate)))
    });
    push(found, Quality::Vibrato, depth, |reference, candidate| {
        (candidate - reference) / VIBRATO_CENTS
    });
    let rate = average(pairs, |reference, candidate| {
        Some((
            reference.pitch.vibrato?.rate_hz,
            candidate.pitch.vibrato?.rate_hz,
        ))
    });
    push(found, Quality::VibratoRate, rate, |reference, candidate| {
        (candidate - reference) / 0.7
    });
}

fn envelope_differences(pairs: &[(&NoteFeatures, &NoteFeatures)], found: &mut Vec<Difference>) {
    let floor = pairs
        .iter()
        .map(|(reference, _)| reference.envelope.resolution_s)
        .fold(2.0 * CURVE_STEP_S, f32::max);
    let attack = average(pairs, |reference, candidate| {
        Some((reference.envelope.attack_s, candidate.envelope.attack_s))
    });
    push(found, Quality::Attack, attack, |reference, candidate| {
        time_steps(reference, candidate, floor)
    });
    let decay = average(pairs, |reference, candidate| {
        Some((reference.envelope.decay_s?, candidate.envelope.decay_s?))
    });
    push(found, Quality::Decay, decay, |reference, candidate| {
        time_steps(reference, candidate, 2.0 * floor)
    });
    let sustain = average(pairs, |reference, candidate| {
        Some((
            reference.envelope.sustain_db.max(-48.0),
            candidate.envelope.sustain_db.max(-48.0),
        ))
    });
    push(found, Quality::Sustain, sustain, |reference, candidate| {
        (candidate - reference) / LEVEL_DB
    });
    let release = average(pairs, release_times);
    push(found, Quality::Release, release, |reference, candidate| {
        time_steps(reference, candidate, 2.0 * floor)
    });
    let tremolo = average(pairs, |reference, candidate| {
        let depth = |note: &NoteFeatures| note.envelope.tremolo.map_or(0.0, |t| t.depth);
        Some((depth(reference), depth(candidate)))
    });
    push(found, Quality::Tremolo, tremolo, |reference, candidate| {
        (candidate - reference) / TREMOLO_DB
    });
}

fn spectrum_differences(pairs: &[(&NoteFeatures, &NoteFeatures)], found: &mut Vec<Difference>) {
    let centroid = average(pairs, |reference, candidate| {
        let semitones = |note: &NoteFeatures| 12.0 * (note.timbre.centroid_hz.max(1.0)).log2();
        Some((semitones(reference), semitones(candidate)))
    });
    if let Some((reference, candidate)) = centroid {
        found.push(Difference {
            quality: Quality::Brightness,
            reference: (reference / 12.0).exp2(),
            candidate: (candidate / 12.0).exp2(),
            amount: (candidate - reference) / 3.0,
        });
    }
    let regions = [
        (Quality::Low, 0.0, LOW_BELOW_HZ, 4.0),
        (Quality::Mid, LOW_BELOW_HZ, HIGH_ABOVE_HZ, 4.0),
        (Quality::High, HIGH_ABOVE_HZ, f32::INFINITY, 6.0),
    ];
    for (quality, low_hz, high_hz, step) in regions {
        let level = average(pairs, |reference, candidate| {
            let region = |note: &NoteFeatures| {
                total_db(
                    note.timbre
                        .bands
                        .iter()
                        .enumerate()
                        .filter(|(band, _)| (low_hz..high_hz).contains(&band_hz(*band)))
                        .map(|(_, level)| *level),
                )
            };
            Some((region(reference), region(candidate)))
        });
        push(found, quality, level, |reference, candidate| {
            if reference.max(candidate) < FAINT_DB {
                0.0
            } else {
                (candidate.max(FAINT_DB) - reference.max(FAINT_DB)) / step
            }
        });
    }
    let fundamental = average(pairs, |reference, candidate| {
        let first = |note: &NoteFeatures| {
            let slices = &note.harmonics.levels;
            let sum: f32 = slices.iter().filter_map(|slice| slice.first()).sum();
            sum / slices.len().max(1) as f32
        };
        Some((first(reference), first(candidate)))
    });
    push(
        found,
        Quality::Fundamental,
        fundamental,
        |reference, candidate| (candidate - reference) / 4.0,
    );
    let even = average(pairs, |reference, candidate| {
        Some((even_to_odd_db(reference), even_to_odd_db(candidate)))
    });
    push(
        found,
        Quality::EvenHarmonics,
        even,
        |reference, candidate| (candidate - reference) / 8.0,
    );
    let fall = average(pairs, |reference, candidate| {
        Some((brightness_fall(reference)?, brightness_fall(candidate)?))
    });
    push(
        found,
        Quality::BrightnessFall,
        fall,
        |reference, candidate| (candidate - reference) / 4.0,
    );
    let wobble = average(pairs, |reference, candidate| {
        let depth = |note: &NoteFeatures| note.timbre.wobble.map_or(0.0, |wobble| wobble.depth);
        Some((depth(reference), depth(candidate)))
    });
    push(
        found,
        Quality::BrightnessWobble,
        wobble,
        |reference, candidate| (candidate - reference) / 2.0,
    );
    let noise = average(pairs, |reference, candidate| {
        Some((reference.timbre.noise_db, candidate.timbre.noise_db))
    });
    push(found, Quality::Noise, noise, |reference, candidate| {
        (candidate - reference) / NOISE_DB
    });
}

/// Averages over the notes where `values` has an answer, by note length.
fn average(
    pairs: &[(&NoteFeatures, &NoteFeatures)],
    values: impl Fn(&NoteFeatures, &NoteFeatures) -> Option<(f32, f32)>,
) -> Option<(f32, f32)> {
    let (mut wanted, mut found, mut weights) = (0.0, 0.0, 0.0);
    for (reference, candidate) in pairs {
        if let Some(values) = values(reference, candidate) {
            let weight = reference.note.length_s.max(0.05);
            wanted += weight * values.0;
            found += weight * values.1;
            weights += weight;
        }
    }
    (weights > 0.0).then(|| (wanted / weights, found / weights))
}

fn push(
    found: &mut Vec<Difference>,
    quality: Quality,
    values: Option<(f32, f32)>,
    steps: impl Fn(f32, f32) -> f32,
) {
    if let Some((reference, candidate)) = values {
        found.push(Difference {
            quality,
            reference,
            candidate,
            amount: steps(reference, candidate),
        });
    }
}

/// Level of the even harmonics against the odd ones above the fundamental.
fn even_to_odd_db(note: &NoteFeatures) -> f32 {
    let slices = &note.harmonics.levels;
    let sum: f32 = slices
        .iter()
        .map(|slice| {
            let even = total_db(slice.iter().skip(1).step_by(2).copied());
            let odd = total_db(slice.iter().skip(2).step_by(2).copied());
            (even - odd).clamp(-30.0, 10.0)
        })
        .sum();
    sum / slices.len().max(1) as f32
}

/// Semitones the brightness falls from the start of the note to its end.
fn brightness_fall(note: &NoteFeatures) -> Option<f32> {
    let held =
        ((note.note.length_s / BRIGHTNESS_STEP_S) as usize).min(note.timbre.brightness.len());
    let track: Vec<f32> = note.timbre.brightness[..held]
        .iter()
        .copied()
        .flatten()
        .collect();
    if track.len() < 10 {
        return None;
    }
    let part = (track.len() / 6).max(3);
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
    Some(mean(&track[1..=part]) - mean(&track[track.len() - part - 1..track.len() - 1]))
}

fn total_db(levels: impl Iterator<Item = f32>) -> f32 {
    let power: f32 = levels.map(|level| 10.0f32.powf(level / 10.0)).sum();
    10.0 * power.max(1e-12).log10()
}
