//! A change to a sound shows up in the aspect it belongs to.

use std::f32::consts::TAU;

use noctum_analysis::{
    audio::Audio,
    compare::{Aspect, Comparison, Options, compare},
    features::{Features, extract},
    transcribe::NoteEvent,
};

const RATE: u32 = 48_000;

#[test]
fn a_sound_matches_itself() {
    let result = against(Tone::default(), Tone::default());
    assert_eq!(result.score, 100.0, "{result:?}");
    assert!(result.differences.is_empty(), "{:?}", result.differences);
    assert_eq!(result.notes_compared, 1);
}

#[test]
fn loudness_alone_does_not_count() {
    let result = against(
        Tone::default(),
        Tone {
            level: 0.1,
            ..Tone::default()
        },
    );
    assert!(result.score > 97.0, "{result:?}");
}

#[test]
fn a_lower_cutoff_is_darker() {
    let result = against(
        Tone::default(),
        Tone {
            harmonics: 6,
            ..Tone::default()
        },
    );
    assert!(
        words(&result)[..2]
            .iter()
            .any(|word| *word == "darker" || *word == "less_high"),
        "{:?}",
        result.differences
    );
    assert!(distance(&result, Aspect::Pitch) < 0.2, "{result:?}");
    assert!(result.score < 80.0, "{result:?}");
}

#[test]
fn an_octave_down_is_called_a_lower_note() {
    let result = against(
        Tone::default(),
        Tone {
            hz: 110.0,
            harmonics: 80,
            ..Tone::default()
        },
    );
    assert_eq!(words(&result)[0], "lower_note", "{:?}", result.differences);
    assert!((result.differences[0].candidate + 12.0).abs() < 0.2);
}

#[test]
fn a_slow_attack_is_an_envelope_difference() {
    let result = against(
        Tone::default(),
        Tone {
            attack_s: 0.2,
            ..Tone::default()
        },
    );
    assert_eq!(
        words(&result)[0],
        "slower_attack",
        "{:?}",
        result.differences
    );
    assert!(
        distance(&result, Aspect::Envelope) > 2.0 * distance(&result, Aspect::Harmonics),
        "{result:?}"
    );
}

#[test]
fn a_square_has_fewer_even_harmonics_than_a_saw() {
    let result = against(
        Tone::default(),
        Tone {
            square: true,
            ..Tone::default()
        },
    );
    assert!(
        words(&result).contains(&"fewer_even_harmonics"),
        "{:?}",
        result.differences
    );
}

#[test]
fn detuning_the_reference_is_forgiven() {
    let tone = Tone {
        hz: 220.0 * (0.2f32 / 12.0).exp2(),
        ..Tone::default()
    };
    let reference = tone.features();
    let candidate = Tone::default().features();
    let result = compare(&reference, &candidate, Options { tuning_cents: 20.0 });
    assert!(distance(&result, Aspect::Pitch) < 0.3, "{result:?}");
}

#[test]
fn silence_scores_nothing() {
    let result = against(
        Tone::default(),
        Tone {
            level: 0.0,
            ..Tone::default()
        },
    );
    assert_eq!(result.score, 0.0);
    assert_eq!(words(&result), ["silent"]);
}

/// A band-limited saw or square with a linear attack.
#[derive(Clone, Copy)]
struct Tone {
    hz: f32,
    level: f32,
    harmonics: usize,
    attack_s: f32,
    square: bool,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            hz: 220.0,
            level: 0.3,
            harmonics: 40,
            attack_s: 0.005,
            square: false,
        }
    }
}

impl Tone {
    fn features(self) -> Features {
        let samples = (0..RATE as usize * 3 / 2)
            .map(|index| {
                let time = index as f32 / RATE as f32;
                let release = 10.0f32.powf(-150.0 * (time - 1.0).max(0.0) / 20.0);
                let level = self.level * (time / self.attack_s).min(1.0) * release;
                let wave: f32 = (1..=self.harmonics)
                    .step_by(if self.square { 2 } else { 1 })
                    .map(|k| (TAU * self.hz * k as f32 * time).sin() / k as f32)
                    .sum();
                level * wave
            })
            .collect();
        // The note asked for is A below middle C, whatever the tone plays.
        extract(
            &Audio::mono_from(RATE, samples),
            &[NoteEvent {
                midi: 57.0,
                start_s: 0.0,
                length_s: 1.0,
                level_db: 0.0,
                confidence: 1.0,
            }],
        )
    }
}

fn against(reference: Tone, candidate: Tone) -> Comparison {
    compare(
        &reference.features(),
        &candidate.features(),
        Options::default(),
    )
}

fn words(result: &Comparison) -> Vec<&'static str> {
    result.differences.iter().map(|d| d.word()).collect()
}

fn distance(result: &Comparison, aspect: Aspect) -> f32 {
    result
        .distances
        .iter()
        .find(|(other, _)| *other == aspect)
        .and_then(|(_, distance)| *distance)
        .unwrap()
}
