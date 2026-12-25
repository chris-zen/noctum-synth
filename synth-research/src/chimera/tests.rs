extern crate std;

use std::{vec, vec::Vec};

use crate::chimera::{BodyKind, ExciterKind, Patch, Voice};

const SAMPLE_RATE: f32 = 48_000.0;

#[test]
fn bodies_play_in_tune() {
    for body in [BodyKind::String, BodyKind::Modal] {
        for note in [36_u8, 57, 81] {
            let mut voice = Voice::new(SAMPLE_RATE);
            voice.set_patch(Patch {
                body,
                damping: 0.1,
                ..Patch::default()
            });
            voice.note_on(note, 1.0);
            let samples = render(&mut voice, 48_000);
            let expected = 440.0 * libm::powf(2.0, (f32::from(note) - 69.0) / 12.0);
            let cents = loudest_near(&samples[4800..], expected);
            assert!(cents.abs() <= 6.0, "{body:?} note {note}: {cents} cents");
        }
    }
}

#[test]
fn extremes_stay_bounded_and_release_to_silence() {
    for exciter in [ExciterKind::Saw, ExciterKind::Noise] {
        for body in [BodyKind::Dry, BodyKind::String, BodyKind::Modal] {
            for value in [0.0, 1.0] {
                for note in [12_u8, 60, 120] {
                    let mut voice = Voice::new(SAMPLE_RATE);
                    voice.set_patch(Patch {
                        exciter,
                        body,
                        colour: value,
                        shape: value,
                        contour: value,
                        structure: value,
                        brightness: value,
                        damping: 0.0,
                    });
                    voice.note_on(note, 1.0);
                    let held = render(&mut voice, 24_000);
                    assert!(held.iter().all(|s| s.is_finite() && s.abs() <= 1.6));
                    voice.note_off();
                    let tail = render(&mut voice, 96_000);
                    let last = &tail[tail.len() - 4800..];
                    assert!(
                        last.iter().all(|s| s.abs() < 0.01),
                        "{exciter:?} {body:?} {value} note {note} still sounds"
                    );
                }
            }
        }
    }
}

fn render(voice: &mut Voice, count: usize) -> Vec<f32> {
    let mut samples = vec![0.0; count];
    samples.fill_with(|| voice.render());
    samples
}

/// Cents from `expected` to the strongest frequency within a semitone of it.
fn loudest_near(samples: &[f32], expected: f32) -> f32 {
    (-100..=100)
        .map(|cents| {
            let hertz = expected * libm::powf(2.0, cents as f32 / 1200.0);
            let step = core::f32::consts::TAU * hertz / SAMPLE_RATE;
            let (mut real, mut imaginary) = (0.0_f64, 0.0_f64);
            for (index, sample) in samples.iter().enumerate() {
                let window = 0.5
                    - 0.5
                        * libm::cosf(core::f32::consts::TAU * index as f32 / samples.len() as f32);
                let angle = f64::from(step) * index as f64;
                real += f64::from(sample * window) * libm::cos(angle);
                imaginary += f64::from(sample * window) * libm::sin(angle);
            }
            (cents as f32, real * real + imaginary * imaginary)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(cents, _)| cents)
        .expect("cents range is not empty")
}
