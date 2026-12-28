//! Separation against a synthetic track whose bass line is known.

mod common;

use noctum_analysis::{
    audio::Audio,
    pitch::hz_to_midi,
    separate::{
        DspSeparator, HeldNote, Separation, SeparationRequest, Separator, Target, Verdict,
        stereo::similarity,
    },
    stft::{Grid, Stft},
};

use crate::common::{BASS_LINE, Mix, NOTE_LENGTH_S, STEP_S, mix};

#[test]
fn the_centre_mask_drops_the_wide_pad() {
    let Mix { mix, bass } = mix(false);
    let left = Stft::forward(mix.left(), 4_096, 512);
    let right = Stft::forward(mix.right(), 4_096, 512);
    let centre = Grid {
        values: similarity(&left, &right)
            .values
            .iter()
            .map(|value| value.powi(4))
            .collect(),
        ..similarity(&left, &right)
    };
    let extracted = Audio::mono_from(mix.sample_rate, left.masked(&centre).inverse());
    let gain = sdr(&bass, &extracted) - sdr(&bass, &mix);
    assert!(gain > 1.0, "gain {gain} dB");
}

#[test]
fn the_bass_line_comes_out_of_the_mix() {
    for (with_kick, least_gain) in [(false, 8.0), (true, 5.0)] {
        let Mix { mix, bass } = mix(with_kick);
        let result = bass_of(&mix);
        let before = sdr(&bass, &mix);
        let after = sdr(&bass, &result.extracted);
        assert!(
            after - before > least_gain,
            "kick {with_kick}: {before} -> {after}"
        );
        let quality = result.quality.pitched.unwrap();
        assert_ne!(quality.verdict, Verdict::Poor, "{quality:?}");
    }
}

#[test]
fn the_tracked_pitches_are_the_notes_played() {
    for with_kick in [false, true] {
        let result = bass_of(&mix(with_kick).mix);
        let track = result.template.unwrap().track;
        let heard: Vec<Option<f32>> = BASS_LINE
            .iter()
            .enumerate()
            .map(|(step, _)| {
                // The middle of each note.
                let time = step as f32 * STEP_S + NOTE_LENGTH_S * 0.5;
                track.hz[(time / track.hop_s) as usize].map(hz_to_midi)
            })
            .collect();
        for (step, (heard, note)) in heard.iter().zip(BASS_LINE).enumerate() {
            let heard = heard.unwrap_or_else(|| panic!("kick {with_kick}: step {step} unheard"));
            assert!(
                (heard - f32::from(note)).abs() < 0.3,
                "kick {with_kick}: step {step} is {heard}, not {note}"
            );
        }
    }
}

#[test]
fn known_notes_replace_pitch_tracking() {
    let Mix { mix, bass } = mix(true);
    let mut request = SeparationRequest::new(Target::Bass);
    request.notes = BASS_LINE
        .iter()
        .enumerate()
        .map(|(step, note)| HeldNote {
            midi: f32::from(*note),
            start_s: step as f32 * STEP_S,
            length_s: NOTE_LENGTH_S,
        })
        .collect();
    let result = DspSeparator.separate(&mix, &request).unwrap();
    let gain = sdr(&bass, &result.extracted) - sdr(&bass, &mix);
    assert!(gain > 5.0, "gain {gain} dB");
    assert_eq!(result.quality.pitched.unwrap().octave_doubt, 0.0);
}

#[test]
fn steady_and_transient_targets_split_a_tone_from_clicks() {
    let tone: Vec<f32> = (0..96_000)
        .map(|index| 0.3 * (index as f32 * 0.05).sin())
        .collect();
    // Four 5 ms bursts of noise.
    let mut noise = 1u32;
    let clicks: Vec<f32> = (0..96_000)
        .map(|index| {
            noise = noise.wrapping_mul(48_271) % 0x7fff_ffff;
            if (12_000..12_240).contains(&(index % 24_000)) {
                noise as f32 / 0x7fff_ffff as f32 * 1.4 - 0.7
            } else {
                0.0
            }
        })
        .collect();
    let mixed = Audio::mono_from(
        48_000,
        tone.iter().zip(&clicks).map(|(a, b)| a + b).collect(),
    );
    for (target, truth) in [(Target::Harmonic, tone), (Target::Percussive, clicks)] {
        let result = DspSeparator
            .separate(&mixed, &SeparationRequest::new(target))
            .unwrap();
        let truth = Audio::mono_from(48_000, truth);
        let gain = sdr(&truth, &result.extracted) - sdr(&truth, &mixed);
        assert!(gain > 6.0, "{target:?}: gain {gain} dB");
        assert!(result.template.is_none());
    }
}

#[test]
fn silence_has_no_bass() {
    let silent = Audio::mono_from(48_000, vec![0.0; 48_000]);
    let result = bass_of(&silent);
    assert_eq!(power(&result.extracted), 0.0);
    assert_eq!(result.quality.pitched.unwrap().verdict, Verdict::Poor);
}

#[test]
fn what_is_extracted_and_what_is_left_add_up() {
    let input = mix(true).mix;
    let result = bass_of(&input);
    for (channel, samples) in input.channels.iter().enumerate() {
        for (index, sample) in samples.iter().enumerate() {
            let sum = result.extracted.channels[channel][index]
                + result.residual.channels[channel][index];
            assert!((sum - sample).abs() < 1e-6);
        }
    }
}

#[test]
fn a_mono_file_has_no_centre_to_extract() {
    let mono = Audio::mono_from(48_000, vec![0.1; 48_000]);
    let request = SeparationRequest::new(Target::Centre);
    assert!(DspSeparator.separate(&mono, &request).is_err());
}

fn power(audio: &Audio) -> f64 {
    audio
        .left()
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum()
}

fn bass_of(mix: &Audio) -> Separation {
    DspSeparator
        .separate(mix, &SeparationRequest::new(Target::Bass))
        .unwrap()
}

/// Signal-to-distortion ratio of the left channel of `estimate` against the
/// true part, in dB.
fn sdr(truth: &Audio, estimate: &Audio) -> f64 {
    let mut signal = 0.0;
    let mut error = 0.0;
    for (truth, estimate) in truth.left().iter().zip(estimate.left()) {
        signal += f64::from(*truth).powi(2);
        error += f64::from(truth - estimate).powi(2);
    }
    10.0 * (signal / error).log10()
}
