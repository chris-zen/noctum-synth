//! Which knobs of Talos move a difference the right way.

use noctum_analysis::compare::observation::{Difference, Quality};
use noctum_desktop_core::mcp::hints::{Hint, phrases};

use crate::mcp::render::RenderSnapshot;

impl RenderSnapshot {
    /// Suggestions for this kit, which was the candidate. They say N for the voice, as
    /// the sound does not tell which one it was.
    pub fn hints(&self, difference: &Difference) -> Vec<String> {
        let suggestions = suggestions(difference).into_iter();
        let hints = suggestions.map(|text| Hint::Do(text.to_owned())).collect();
        phrases(hints, |_| None)
    }
}

fn suggestions(difference: &Difference) -> Vec<&'static str> {
    let more = difference.amount > 0.0;
    match (difference.quality, more) {
        (Quality::Silent, _) => vec![
            "play the notes in voice_N_note: other notes hit nothing",
            "raise voice_N_level, and set voice_N_mute off",
        ],
        (Quality::Register | Quality::Tuning, true) => vec!["lower voice_N_tune"],
        (Quality::Register | Quality::Tuning, false) => vec!["raise voice_N_tune"],
        (
            Quality::Vibrato | Quality::VibratoRate | Quality::Tremolo | Quality::BrightnessWobble,
            _,
        ) => vec!["a drum has no vibrato: move a knob with a track of set_gated_sequence"],
        (Quality::Attack, true) => vec![
            "for a Hat lower Attack (voice_N_own_2)",
            "for a Skin or a Bar raise Mallet (voice_N_own_2)",
            "for a Kick raise Click (voice_N_own_2)",
        ],
        (Quality::Attack, false) => vec![
            "for a Hat raise Attack (voice_N_own_2)",
            "for a Plate raise Bloom (voice_N_own_1)",
            "for a Skin or a Bar lower Mallet (voice_N_own_2)",
        ],
        (Quality::Decay | Quality::Sustain | Quality::Release, true) => {
            vec![
                "lower voice_N_decay",
                "lower voice_N_reverb and voice_N_delay",
            ]
        }
        (Quality::Decay | Quality::Sustain | Quality::Release, false) => {
            vec!["raise voice_N_decay", "raise voice_N_reverb"]
        }
        (Quality::Brightness | Quality::High, true) => vec!["lower voice_N_color"],
        (Quality::Brightness | Quality::High, false) => {
            vec!["raise voice_N_color", "raise voice_N_drive"]
        }
        (Quality::Low | Quality::Fundamental, true) => {
            vec!["raise voice_N_color", "raise voice_N_tune"]
        }
        (Quality::Low | Quality::Fundamental, false) => {
            vec!["lower voice_N_color", "lower voice_N_tune"]
        }
        (Quality::Mid | Quality::EvenHarmonics, true) => {
            vec!["lower voice_N_drive", "change voice_N_shape"]
        }
        (Quality::Mid | Quality::EvenHarmonics, false) => {
            vec!["raise voice_N_drive", "change voice_N_shape"]
        }
        (Quality::BrightnessFall, _) => {
            vec!["take another voice_N_model: each darkens in its own way"]
        }
        (Quality::Noise, true) => {
            vec![
                "lower voice_N_shape of a Snare or a Hat",
                "lower Noise of a Tom (voice_N_own_2)",
            ]
        }
        (Quality::Noise, false) => {
            vec![
                "raise voice_N_shape of a Snare or a Hat",
                "raise Noise of a Tom (voice_N_own_2)",
            ]
        }
        (Quality::Width, true) => vec!["bring voice_N_pan to 0", "lower voice_N_reverb"],
        (Quality::Width, false) => vec!["move voice_N_pan apart", "raise voice_N_reverb"],
    }
}
