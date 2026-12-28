//! Which controls of this instrument move a difference the right way.

use noctum_analysis::compare::observation::{Difference, Quality};
use noctum_desktop_core::mcp::hints::{Hint, phrases};
use noctum_hesper::instrument::{LayerId, LayerMode, LayerPatch, ParamId, ParamSpec};

use crate::mcp::render::RenderSnapshot;

impl RenderSnapshot {
    /// Suggestions for this patch, which was the candidate.
    pub fn hints(&self, difference: &Difference) -> Vec<String> {
        hints(difference, self)
    }
}

fn hints(difference: &Difference, snapshot: &RenderSnapshot) -> Vec<String> {
    let id = match snapshot.patch.mode {
        LayerMode::Normal => snapshot.edit_layer,
        LayerMode::Stack | LayerMode::Split => LayerId::A,
    };
    let layer = snapshot.patch.layer(id);
    phrases(suggestions(difference, layer), |key| value_of(layer, key))
}

fn suggestions(difference: &Difference, layer: &LayerPatch) -> Vec<Hint> {
    use Hint::{Do, Lower, Raise, Set};
    let more = difference.amount > 0.0;
    let on = |key: &str| value_of(layer, key).is_some_and(|(_, value)| value > 0.0);
    match (difference.quality, more) {
        (Quality::Silent, _) => vec![
            Raise("osc1_level"),
            Raise("program_volume"),
            Raise("amp_env_amount"),
            Raise("filter_cutoff"),
        ],
        (Quality::Register, _) => {
            let semitones = -difference.candidate.round() as i32;
            let mut moves = vec![Do(format!(
                "move the oscillators by {semitones:+} semitones (osc1_frequency, osc2_frequency)"
            ))];
            if !more && on("sub_osc_level") {
                moves.push(Lower("sub_osc_level"));
            }
            moves
        }
        (Quality::Tuning, _) => vec![
            Set("osc1_fine_tune", "retune"),
            Set("osc2_fine_tune", "retune"),
            Lower("osc_slop"),
        ],
        (Quality::Vibrato, true) => vec![Do(
            "reduce the LFO or modulation that moves oscillator pitch".to_owned(),
        )],
        (Quality::Vibrato, false) => vec![Do(
            "route an LFO to oscillator pitch (lfoN_destination) and set lfoN_rate and a small \
             lfoN_depth"
                .to_owned(),
        )],
        (Quality::VibratoRate, true) => vec![Do("lower the rate of the pitch LFO".to_owned())],
        (Quality::VibratoRate, false) => vec![Do("raise the rate of the pitch LFO".to_owned())],
        (Quality::Attack, true) => vec![Lower("amp_eg_attack"), Lower("filter_eg_attack")],
        (Quality::Attack, false) => vec![Raise("amp_eg_attack"), Raise("filter_eg_attack")],
        (Quality::Decay, true) => vec![Lower("amp_eg_decay"), Lower("filter_eg_decay")],
        (Quality::Decay, false) => vec![Raise("amp_eg_decay"), Raise("filter_eg_decay")],
        (Quality::Sustain, true) => vec![Lower("amp_eg_sustain"), Raise("amp_eg_decay")],
        (Quality::Sustain, false) => vec![Raise("amp_eg_sustain"), Lower("amp_eg_decay")],
        (Quality::Release, true) => vec![
            Lower("amp_eg_release"),
            Lower("filter_eg_release"),
            Lower("effect_mix"),
        ],
        (Quality::Release, false) => vec![
            Raise("amp_eg_release"),
            Raise("filter_eg_release"),
            Set("effect_type", "a reverb or delay tail also lengthens"),
        ],
        (Quality::Brightness, true) => vec![
            Lower("filter_cutoff"),
            Lower("filter_env_amount"),
            Lower("filter_key_track"),
            Set("filter_poles", "4 poles cut more"),
        ],
        (Quality::Brightness, false) => vec![
            Raise("filter_cutoff"),
            Raise("filter_env_amount"),
            Raise("filter_key_track"),
            Set("filter_poles", "2 poles keep more"),
        ],
        (Quality::High, true) => vec![
            Lower("filter_cutoff"),
            Lower("filter_resonance"),
            Lower("noise_level"),
        ],
        (Quality::High, false) => vec![Raise("filter_cutoff"), Raise("filter_resonance")],
        (Quality::Low, true) => vec![
            Lower("sub_osc_level"),
            Raise("filter_resonance"),
            Do("move an oscillator up an octave".to_owned()),
        ],
        (Quality::Low, false) => vec![
            Raise("sub_osc_level"),
            Lower("filter_resonance"),
            Do("move an oscillator down an octave".to_owned()),
        ],
        (Quality::Mid, true) => vec![Lower("filter_resonance"), Lower("filter_cutoff")],
        (Quality::Mid, false) => vec![Raise("filter_resonance"), Raise("filter_cutoff")],
        (Quality::Fundamental, true) => vec![
            Raise("filter_cutoff"),
            Set("osc1_waveform", "Saw or Pulse has more above it"),
        ],
        (Quality::Fundamental, false) => vec![
            Lower("filter_cutoff"),
            Set("osc1_waveform", "Triangle has the most fundamental"),
        ],
        (Quality::EvenHarmonics, true) => vec![
            Set("osc1_waveform", "Pulse at half width or Triangle drop them"),
            Set("osc1_shape_mod", "towards a half-width pulse"),
        ],
        (Quality::EvenHarmonics, false) => vec![
            Set("osc1_waveform", "Saw has them"),
            Set("osc1_shape_mod", "away from a half-width pulse"),
        ],
        (Quality::BrightnessFall, true) => vec![
            Lower("filter_env_amount"),
            Raise("filter_eg_sustain"),
            Raise("filter_eg_decay"),
        ],
        (Quality::BrightnessFall, false) => vec![
            Raise("filter_env_amount"),
            Lower("filter_eg_sustain"),
            Lower("filter_eg_decay"),
        ],
        (Quality::BrightnessWobble, true) => vec![Do(
            "reduce the LFO or modulation on cutoff or pulse width".to_owned(),
        )],
        (Quality::BrightnessWobble, false) => vec![Do(
            "route an LFO to the filter cutoff, or detune the oscillators".to_owned(),
        )],
        (Quality::Tremolo, true) => vec![Do(
            "reduce the LFO on the amplifier, or the beating between oscillators".to_owned(),
        )],
        (Quality::Tremolo, false) => vec![Do(
            "route an LFO to the amplifier (lfoN_destination VCA)".to_owned(),
        )],
        (Quality::Noise, true) => vec![Lower("noise_level"), Lower("filter_audio_mod")],
        (Quality::Noise, false) => vec![Raise("noise_level"), Raise("filter_audio_mod")],
        (Quality::Width, true) => vec![
            Lower("pan_spread"),
            Lower("effect_mix"),
            Lower("unison_detune"),
        ],
        (Quality::Width, false) => vec![
            Raise("pan_spread"),
            Set("effect_type", "a chorus or stereo delay widens"),
            Raise("unison_detune"),
        ],
    }
}

/// A parameter of `layer` by key, hidden ones excluded.
fn value_of(layer: &LayerPatch, key: &str) -> Option<(&'static ParamSpec, f32)> {
    let mut found = None;
    layer.for_each_param(|id: ParamId, value| {
        let spec = id.spec();
        if spec.key == key && !spec.hidden {
            found = Some((spec, value));
        }
    });
    found
}

#[cfg(test)]
mod tests {
    use noctum_analysis::compare::observation::{Difference, Quality};
    use noctum_desktop_core::mcp::hints::Hint;
    use noctum_hesper::instrument::{LayerPatch, ParamId};

    use crate::mcp::hints::{suggestions, value_of};

    #[test]
    fn every_named_control_exists() {
        let layer = LayerPatch::default();
        let all = [
            Quality::Silent,
            Quality::Register,
            Quality::Tuning,
            Quality::Vibrato,
            Quality::VibratoRate,
            Quality::Attack,
            Quality::Decay,
            Quality::Sustain,
            Quality::Release,
            Quality::Brightness,
            Quality::Low,
            Quality::Mid,
            Quality::High,
            Quality::Fundamental,
            Quality::EvenHarmonics,
            Quality::BrightnessFall,
            Quality::BrightnessWobble,
            Quality::Tremolo,
            Quality::Noise,
            Quality::Width,
        ];
        for quality in all {
            for amount in [2.0, -2.0] {
                for hint in suggestions(&difference(quality, amount), &layer) {
                    let Some(key) = hint.key() else {
                        continue;
                    };
                    let known = ParamId::ALL
                        .iter()
                        .any(|id| id.spec().key == key && !id.spec().hidden);
                    assert!(known, "{quality:?}: {key}");
                }
            }
        }
    }

    #[test]
    fn a_control_at_its_end_is_not_suggested() {
        let layer = LayerPatch::default();
        let (spec, value) = value_of(&layer, "noise_level").unwrap();
        assert_eq!(value, spec.min);
        let phrase = |hint: Hint| hint.phrase(|key| value_of(&layer, key));
        assert_eq!(phrase(Hint::Lower("noise_level")), None);
        let raise = phrase(Hint::Raise("noise_level")).unwrap();
        assert!(raise.starts_with("raise noise_level (now "), "{raise}");
    }

    fn difference(quality: Quality, amount: f32) -> Difference {
        Difference {
            quality,
            reference: 0.0,
            candidate: 12.0,
            amount,
        }
    }
}
