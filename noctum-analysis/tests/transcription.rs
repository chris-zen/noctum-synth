//! Notes read back from synthetic single lines.

mod common;

use noctum_analysis::{audio::Audio, transcribe::transcribe};

use crate::common::{BASS_LINE, NOTE_LENGTH_S, RATE, STEP_S, midi_hz, mix};

#[test]
fn a_bass_line_is_read_back() {
    let result = transcribe(&mix(false).bass);
    assert_eq!(result.notes.len(), BASS_LINE.len(), "{:?}", result.notes);
    for (step, (note, expected)) in result.notes.iter().zip(BASS_LINE).enumerate() {
        assert!(
            (note.midi - f32::from(expected)).abs() < 0.1,
            "{step}: {note:?}"
        );
        assert!(
            (note.start_s - step as f32 * STEP_S).abs() < 0.025,
            "{step}: {note:?}"
        );
        assert!(
            (note.length_s - NOTE_LENGTH_S).abs() < 0.04,
            "{step}: {note:?}"
        );
    }
    let tempo = result.tempo.unwrap();
    assert!((tempo.bpm - 120.0).abs() <= 1.0, "{tempo:?}");
    assert!(result.tuning_cents.abs() < 3.0);
}

#[test]
fn legato_notes_are_told_apart() {
    let mut phase = 0.0f32;
    let samples: Vec<f32> = (0..RATE as usize * 3 / 2)
        .map(|index| {
            let note = [57.0, 60.0, 64.0][index * 2 / RATE as usize];
            phase += midi_hz(note) / RATE as f32;
            0.4 * (std::f32::consts::TAU * phase).sin()
        })
        .collect();
    let result = transcribe(&Audio::mono_from(RATE, samples));
    let notes: Vec<i32> = result.notes.iter().map(|n| n.midi.round() as i32).collect();
    assert_eq!(notes, [57, 60, 64], "{:?}", result.notes);
    assert!(
        (result.notes[1].start_s - 0.5).abs() < 0.04,
        "{:?}",
        result.notes
    );
}

#[test]
fn the_release_of_a_single_note_is_not_counted_as_held() {
    // Held for 1 s at a steady level, then released over about half a second.
    let result = transcribe(&single_note(220.0, 1.0, 0.1));
    assert_eq!(result.notes.len(), 1, "{:?}", result.notes);
    let note = result.notes[0];
    assert!((note.start_s - 0.1).abs() < 0.01, "{note:?}");
    assert!((note.length_s - 1.0).abs() < 0.05, "{note:?}");
}

#[test]
fn a_detuned_line_reports_its_tuning() {
    let result = transcribe(&single_note(440.0 * (0.3f32 / 12.0).exp2(), 0.8, 0.0));
    assert!(
        (result.tuning_cents - 30.0).abs() < 3.0,
        "{}",
        result.tuning_cents
    );
}

#[test]
fn silence_and_noise_have_no_notes() {
    assert!(
        transcribe(&Audio::mono_from(RATE, vec![0.0; 48_000]))
            .notes
            .is_empty()
    );
    let mut noise = 1u32;
    let samples = (0..48_000)
        .map(|_| {
            noise = noise.wrapping_mul(48_271) % 0x7fff_ffff;
            noise as f32 / 0x7fff_ffff as f32 - 0.5
        })
        .collect();
    let result = transcribe(&Audio::mono_from(RATE, samples));
    assert!(result.notes.is_empty(), "{:?}", result.notes);
    assert!(result.unpitched > 0);
}

/// A tone that starts after `delay_s`, holds for `held_s` and falls 90 dB per
/// second.
fn single_note(hz: f32, held_s: f32, delay_s: f32) -> Audio {
    let samples = (0..RATE as usize * 2)
        .map(|index| {
            let time = index as f32 / RATE as f32 - delay_s;
            if time < 0.0 {
                return 0.0;
            }
            let release = 10.0f32.powf(-90.0 * (time - held_s).max(0.0) / 20.0);
            let level = 0.4 * (time / 0.005).min(1.0) * release;
            level * (std::f32::consts::TAU * hz * time).sin()
        })
        .collect();
    Audio::mono_from(RATE, samples)
}
