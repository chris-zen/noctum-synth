//! A small synthetic track with a known bass line, so that separation can be
//! scored against the truth.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::f32::consts::TAU;

use noctum_analysis::audio::Audio;

pub const RATE: u32 = 48_000;
/// Eighth notes at 120 BPM.
pub const STEP_S: f32 = 0.25;
pub const NOTE_LENGTH_S: f32 = 0.2;
/// MIDI notes of the bass line, one per step.
pub const BASS_LINE: [u8; 16] = [
    36, 36, 43, 36, 39, 36, 41, 43, 36, 36, 48, 36, 39, 41, 34, 31,
];

pub struct Mix {
    pub mix: Audio,
    /// The bass alone, as it sits in the mix.
    pub bass: Audio,
}

/// Four seconds of bass, hats, a wide chord pad and, if asked, a kick on every
/// beat. The rest of the track is about as loud as the bass, and the pad is a C
/// chord over a C bass, so many of their partials coincide.
pub fn mix(with_kick: bool) -> Mix {
    let frames = (BASS_LINE.len() as f32 * STEP_S * RATE as f32) as usize;
    let bass = bass_line(frames);
    let (pad_left, pad_right) = pad(frames);
    let hats = hats(frames);
    let kick = if with_kick {
        kick(frames)
    } else {
        vec![0.0; frames]
    };
    let side = |pad: &[f32], hat_gain: f32| -> Vec<f32> {
        (0..frames)
            .map(|index| bass[index] + kick[index] + pad[index] + hats[index] * hat_gain)
            .collect()
    };
    Mix {
        mix: Audio::stereo_from(RATE, side(&pad_left, 0.6), side(&pad_right, 1.0)),
        bass: Audio::stereo_from(RATE, bass.clone(), bass),
    }
}

pub fn midi_hz(midi: f32) -> f32 {
    440.0 * ((midi - 69.0) / 12.0).exp2()
}

/// A filtered sawtooth per note.
fn bass_line(frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    for (step, note) in BASS_LINE.iter().enumerate() {
        let start = (step as f32 * STEP_S * RATE as f32) as usize;
        let hz = midi_hz(f32::from(*note));
        for index in 0..(NOTE_LENGTH_S * RATE as f32) as usize {
            let time = index as f32 / RATE as f32;
            let gate = (time / 0.005).min(1.0) * ((NOTE_LENGTH_S - time) / 0.01).min(1.0);
            let tone: f32 = (1..=30)
                .map(|k| {
                    let harmonic = hz * k as f32;
                    let filter = 1.0 / (1.0 + (harmonic / 700.0).powi(4)).sqrt();
                    filter * (TAU * harmonic * time).sin() / k as f32
                })
                .sum();
            out[start + index] = 0.22 * gate * (1.0 - 0.3 * time / NOTE_LENGTH_S) * tone;
        }
    }
    out
}

/// A falling sine on every beat.
fn kick(frames: usize) -> Vec<f32> {
    let beat = RATE as usize / 2;
    (0..frames)
        .map(|index| {
            let time = (index % beat) as f32 / RATE as f32;
            let phase = TAU * (45.0 * time + 75.0 * 0.03 * (1.0 - (-time / 0.03).exp()));
            0.5 * (-time / 0.07).exp() * (time / 0.002).min(1.0) * phase.sin()
        })
        .collect()
}

/// Bright noise bursts on the off-beats.
fn hats(frames: usize) -> Vec<f32> {
    let beat = RATE as usize / 2;
    let mut noise = 0x9e37_79b9u32;
    let mut previous = 0.0;
    (0..frames)
        .map(|index| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let white = noise as f32 / u32::MAX as f32 - 0.5;
            let bright = white - previous;
            previous = white;
            let time = ((index + beat / 2) % beat) as f32 / RATE as f32;
            0.4 * (-time / 0.02).exp() * bright
        })
        .collect()
}

/// A held C major chord, detuned differently left and right.
fn pad(frames: usize) -> (Vec<f32>, Vec<f32>) {
    let channel = |detune: f32, phase: f32| -> Vec<f32> {
        (0..frames)
            .map(|index| {
                let time = index as f32 / RATE as f32;
                [60.0, 64.0, 67.0]
                    .iter()
                    .map(|note| {
                        let hz = midi_hz(note + detune);
                        (1..=8)
                            .map(|k| {
                                (TAU * hz * k as f32 * time + phase * k as f32).sin() / k as f32
                            })
                            .sum::<f32>()
                    })
                    .sum::<f32>()
                    * 0.07
            })
            .collect()
    };
    (channel(-0.08, 0.0), channel(0.09, 2.1))
}
