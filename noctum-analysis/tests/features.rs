//! Features of signals whose answers are known.

use std::f32::consts::TAU;

use noctum_analysis::{
    audio::Audio,
    features::{Features, extract},
    transcribe::NoteEvent,
};

const RATE: u32 = 48_000;
/// Every test note starts here.
const START_S: f32 = 0.1;

#[test]
fn vibrato_rate_and_depth_are_measured() {
    let mut phase = 0.0f32;
    let samples = note(2.0, 2.0, |time| {
        let cents = 30.0 * (TAU * 5.0 * time).sin();
        phase += 220.0 * (cents / 1200.0).exp2() / RATE as f32;
        0.4 * (TAU * phase).sin()
    });
    let features = measure(samples, 57.0, 2.0);
    let vibrato = features.notes[0].pitch.vibrato.unwrap();
    assert!((vibrato.rate_hz - 5.0).abs() <= 0.2, "{vibrato:?}");
    assert!((vibrato.depth - 30.0).abs() <= 3.0, "{vibrato:?}");
    assert!(features.notes[0].pitch.cents.abs() < 3.0);
}

#[test]
fn a_steady_tone_has_no_modulation() {
    let samples = note(2.0, 1.5, |time| 0.4 * (TAU * 220.0 * time).sin());
    let note = &measure(samples, 57.0, 1.5).notes[0];
    assert_eq!(note.pitch.vibrato, None);
    assert_eq!(note.envelope.tremolo, None);
    assert_eq!(note.timbre.wobble, None);
    assert_eq!(note.envelope.decay_s, None);
    assert!(note.envelope.sustain_db > -0.5);
}

#[test]
fn envelope_stages_are_timed() {
    // Linear attack of 0.1 s, a decay to -12 dB at 60 dB/s, release at 100 dB/s.
    let samples = note(2.0, 2.0, |time| {
        let level_db = if time < 1.0 {
            -(60.0 * (time - 0.1).max(0.0)).min(12.0)
        } else {
            -12.0 - 100.0 * (time - 1.0)
        };
        let attack = (time / 0.1).min(1.0);
        0.5 * attack * 10.0f32.powf(level_db / 20.0) * (TAU * 440.0 * time).sin()
    });
    let envelope = &measure(samples, 69.0, 1.0).notes[0].envelope;
    assert!(
        (envelope.attack_s - 0.08).abs() <= 0.012,
        "{}",
        envelope.attack_s
    );
    // From the peak to 3 dB above the sustain: 9 dB at 60 dB/s.
    let decay = envelope.decay_s.unwrap();
    assert!((decay - 0.15).abs() <= 0.025, "{decay}");
    assert!(
        (envelope.sustain_db + 12.0).abs() <= 1.0,
        "{}",
        envelope.sustain_db
    );
    // 30 dB at 100 dB/s.
    let release = envelope.release_s.unwrap();
    assert!((release - 0.3).abs() <= 0.045, "{release}");
}

#[test]
fn harmonic_levels_match_the_recipe() {
    let amplitudes = [1.0f32, 0.5, 0.0, 0.25, 0.125];
    let total: f32 = amplitudes.iter().map(|a| a * a).sum();
    let samples = note(1.5, 1.2, |time| {
        amplitudes
            .iter()
            .enumerate()
            .map(|(index, amplitude)| {
                0.2 * amplitude * (TAU * 110.0 * (index + 1) as f32 * time).sin()
            })
            .sum()
    });
    let features = measure(samples, 45.0, 1.2);
    for slice in &features.notes[0].harmonics.levels {
        for (index, amplitude) in amplitudes.iter().enumerate() {
            if *amplitude > 0.0 {
                let expected = 10.0 * (amplitude * amplitude / total).log10();
                assert!((slice[index] - expected).abs() <= 0.5, "{index}: {slice:?}");
            } else {
                assert!(slice[index] < -45.0, "{slice:?}");
            }
        }
    }
}

#[test]
fn noise_and_brightness_follow_the_signal() {
    let tone = note(1.5, 1.2, |time| 0.4 * (TAU * 220.0 * time).sin());
    let mut random = 1u32;
    let hissy = note(1.5, 1.2, |time| {
        random = random.wrapping_mul(48_271) % 0x7fff_ffff;
        let hiss = random as f32 / 0x7fff_ffff as f32 - 0.5;
        0.4 * (TAU * 220.0 * time).sin() + 0.1 * hiss
    });
    let clean = &measure(tone, 57.0, 1.2).notes[0].timbre;
    let noisy = &measure(hissy, 57.0, 1.2).notes[0].timbre;
    assert!(clean.noise_db < -35.0, "{}", clean.noise_db);
    // Noise 0.1 * uniform has 1/96 the power of the tone, about -20 dB.
    assert!((noisy.noise_db + 20.0).abs() < 3.0, "{}", noisy.noise_db);
    // A hundredth of the power at 12 kHz on average lifts 220 Hz to about 340.
    assert!(
        (noisy.centroid_hz - 340.0).abs() < 40.0,
        "{}",
        noisy.centroid_hz
    );
    assert!((clean.centroid_hz - 220.0).abs() < 15.0);
}

#[test]
fn width_is_only_reported_for_stereo() {
    let samples = note(1.0, 0.8, |time| 0.4 * (TAU * 220.0 * time).sin());
    assert_eq!(measure(samples.clone(), 57.0, 0.8).stereo, None);
    let stereo = Audio::stereo_from(RATE, samples.clone(), samples);
    let features = extract(&stereo, &[event(57.0, 0.8)]);
    assert_eq!(features.stereo.unwrap().correlation, 1.0);
}

fn measure(samples: Vec<f32>, midi: f32, length_s: f32) -> Features {
    extract(&Audio::mono_from(RATE, samples), &[event(midi, length_s)])
}

fn event(midi: f32, length_s: f32) -> NoteEvent {
    NoteEvent {
        midi,
        start_s: START_S,
        length_s,
        level_db: 0.0,
        confidence: 1.0,
    }
}

/// `total_s` of audio in which `wave` plays from [`START_S`] for `sounding_s`,
/// or to the end if that is shorter.
fn note(total_s: f32, sounding_s: f32, mut wave: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..(total_s * RATE as f32) as usize)
        .map(|index| {
            let time = index as f32 / RATE as f32 - START_S;
            let release_room = 0.5;
            if time >= 0.0 && time < sounding_s + release_room {
                wave(time)
            } else {
                0.0
            }
        })
        .collect()
}
