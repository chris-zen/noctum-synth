//! Separation against a synthetic track whose bass line is known.

mod common;

use synth_analysis::{
    audio::Audio,
    separate::stereo::similarity,
    stft::{Grid, Stft},
};

use crate::common::{Mix, mix};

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
