//! Which controls of Selkie move a difference the right way.

use noctum_analysis::compare::observation::{Difference, Quality};
use noctum_core::param::ParamSpec;
use noctum_desktop_core::mcp::hints::{Hint, phrases};
use noctum_selkie::{ExciterEngine, PARAMS, ParamId, Patch, ResonatorEngine};

use crate::mcp::render::RenderSnapshot;

impl RenderSnapshot {
    /// Suggestions for this patch, which was the candidate. With layers they are of
    /// the first.
    pub fn hints(&self, difference: &Difference) -> Vec<String> {
        let patch = &self.program.layer(0).program.patch;
        phrases(suggestions(difference, patch), |key| value_of(patch, key))
    }
}

fn suggestions(difference: &Difference, patch: &Patch) -> Vec<Hint> {
    use Hint::{Do, Lower, Raise, Set};
    let route = |text: &str| Do(format!("{text} (set_modulation)"));
    let sustains = patch.exciter.contour >= 0.5;
    match (difference.quality, difference.amount > 0.0) {
        (Quality::Silent, _) => vec![
            Raise("exciter_level"),
            Raise("resonator_level"),
            Raise("exciter_colour"),
            Raise("resonator_brightness"),
        ],
        // It has no transposition.
        (Quality::Register, _) => vec![
            route("remove a route to the Pitch, if there is one"),
            Set(
                "resonator_structure",
                "partials that are not harmonic can be taken for another note",
            ),
        ],
        (Quality::Tuning, _) => vec![
            Set(
                "resonator_structure",
                "a stiff string or a bar is not in tune",
            ),
            Set("comb_tuning", "0 is in tune, with the Comb resonator"),
            Set("fm_fine", "0 is in tune, with the FM exciter"),
        ],
        (Quality::Vibrato, true) => vec![route("lower the amount of the LFO on the Pitch")],
        (Quality::Vibrato, false) => {
            vec![route("route the LFO to the Pitch, 0.2 is a gentle vibrato")]
        }
        (Quality::VibratoRate, true) => vec![Lower("lfo_rate")],
        (Quality::VibratoRate, false) => vec![Raise("lfo_rate")],
        (Quality::Attack, true) => vec![
            route("remove the Envelope on the Level, if there is one"),
            Lower("env_attack"),
            Raise("exciter_colour"),
        ],
        (Quality::Attack, false) => vec![
            route("route the Envelope to the Level with a positive amount"),
            Raise("env_attack"),
        ],
        (Quality::Decay, true) => vec![Raise("resonator_damping"), Lower("exciter_contour")],
        (Quality::Decay, false) => vec![Lower("resonator_damping"), Raise("exciter_contour")],
        (Quality::Sustain, true) => vec![Lower("exciter_contour"), Raise("resonator_damping")],
        (Quality::Sustain, false) if sustains => {
            vec![Raise("exciter_contour"), Raise("exciter_level")]
        }
        (Quality::Sustain, false) => vec![
            Raise("exciter_contour"),
            Lower("resonator_damping"),
            Set("exciter_engine", "Saw, FM, Wavetable and Additive can bow"),
        ],
        (Quality::Release, true) => vec![
            Raise("play_damper"),
            Lower("reverb_mix"),
            Lower("delay_mix"),
        ],
        (Quality::Release, false) => vec![Lower("play_damper"), Raise("reverb_mix")],
        (Quality::Brightness | Quality::High, true) => {
            vec![Lower("exciter_colour"), Lower("resonator_brightness")]
        }
        (Quality::Brightness | Quality::High, false) => {
            vec![Raise("exciter_colour"), Raise("resonator_brightness")]
        }
        (Quality::Low | Quality::Fundamental, true) => {
            vec![Raise("exciter_colour"), Raise("resonator_brightness")]
        }
        (Quality::Low | Quality::Fundamental, false) => vec![
            Lower("exciter_colour"),
            Lower("resonator_brightness"),
            Lower("resonator_structure"),
        ],
        (Quality::Mid, true) => vec![Lower("resonator_brightness"), Lower("exciter_colour")],
        (Quality::Mid, false) => vec![Raise("resonator_brightness"), Raise("exciter_colour")],
        (Quality::EvenHarmonics, more) => even_harmonics(patch, more),
        (Quality::BrightnessFall, true) => vec![
            Raise("resonator_brightness"),
            route("lower the amount of the Envelope on Colour or Brightness"),
        ],
        (Quality::BrightnessFall, false) => vec![
            Lower("resonator_brightness"),
            route("route the Envelope to Colour or Brightness, with env_sustain at 0"),
        ],
        (Quality::BrightnessWobble, true) => {
            vec![route("lower the amount of the LFO on Colour or Brightness")]
        }
        (Quality::BrightnessWobble, false) => {
            vec![route("route the LFO to Colour or Brightness")]
        }
        (Quality::Tremolo, true) => vec![route("lower the amount of the LFO on the Level")],
        (Quality::Tremolo, false) => vec![route("route the LFO to the Level")],
        (Quality::Noise, true) => vec![
            Lower(noise_control(patch)),
            Set("exciter_engine", "Noise has the most noise when it lasts"),
        ],
        (Quality::Noise, false) => vec![
            Raise(noise_control(patch)),
            Set("exciter_engine", "Noise with exciter_contour up"),
        ],
        // Only the reverb is stereo.
        (Quality::Width, true) => vec![Lower("reverb_mix")],
        (Quality::Width, false) => vec![Raise("reverb_mix")],
    }
}

/// The settings of the chosen engines that balance the odd and the even partials.
fn even_harmonics(patch: &Patch, more: bool) -> Vec<Hint> {
    use Hint::{Lower, Raise, Set};
    let mut hints = Vec::new();
    if patch.exciter.engine == ExciterEngine::Additive {
        hints.push(if more {
            Lower("additive_odd_even")
        } else {
            Raise("additive_odd_even")
        });
    }
    match patch.resonator.engine {
        ResonatorEngine::Comb => hints.push(Set(
            "comb_polarity",
            if more {
                "Negative leaves the odd ones"
            } else {
                "Positive has them all"
            },
        )),
        ResonatorEngine::Tube => hints.push(Set(
            "resonator_structure",
            if more {
                "a straight bore, near 0.5, has the odd ones only"
            } else {
                "a bore that widens, at 0, has them all"
            },
        )),
        ResonatorEngine::String => hints.push(if more {
            Lower("string_strike")
        } else {
            Raise("string_strike")
        }),
        ResonatorEngine::Modal => hints.push(if more {
            Lower("modal_strike")
        } else {
            Raise("modal_strike")
        }),
        ResonatorEngine::Dry | ResonatorEngine::Filter => {}
    }
    hints.push(Set(
        "exciter_engine",
        "Saw has them all, and with saw_width at 0.25 the odd ones only",
    ));
    hints
}

/// What makes the patch noisy with the engines it has.
fn noise_control(patch: &Patch) -> &'static str {
    match (patch.exciter.engine, patch.resonator.engine) {
        (_, ResonatorEngine::Tube) => "tube_breath",
        (ExciterEngine::Saw, _) => "saw_scrape",
        (ExciterEngine::Noise, _) => "exciter_contour",
        _ => "exciter_colour",
    }
}

fn value_of(patch: &Patch, key: &str) -> Option<(&'static ParamSpec, f32)> {
    let spec = PARAMS.from_key(key).filter(|spec| !spec.hidden)?;
    let id = ParamId::from_index(spec.index)?;
    Some((spec, patch.param(id)))
}

#[cfg(test)]
mod tests {
    use noctum_analysis::compare::observation::{Difference, Quality};
    use noctum_desktop_core::mcp::hints::phrases;
    use noctum_selkie::{ExciterEngine, Patch, ResonatorEngine};

    use crate::mcp::hints::{suggestions, value_of};

    #[test]
    fn every_difference_has_a_hint_whose_control_exists() {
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
        for exciter in ExciterEngine::ALL {
            for resonator in ResonatorEngine::ALL {
                let mut patch = Patch::default();
                patch.exciter.engine = exciter;
                patch.resonator.engine = resonator;
                for (quality, amount) in all.into_iter().flat_map(|q| [(q, 2.0), (q, -2.0)]) {
                    let hints = suggestions(&difference(quality, amount), &patch);
                    assert!(!hints.is_empty(), "{quality:?}");
                    for key in hints.iter().filter_map(|hint| hint.key()) {
                        assert!(value_of(&patch, key).is_some(), "{quality:?}: {key}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_dark_sound_is_told_to_open_what_is_not_open_yet() {
        let mut patch = Patch::default();
        patch.exciter.colour = 1.0;
        let darker = difference(Quality::Brightness, -2.0);
        let hints = phrases(suggestions(&darker, &patch), |key| value_of(&patch, key));
        assert_eq!(hints, ["raise resonator_brightness (now 0.6)"]);
    }

    fn difference(quality: Quality, amount: f32) -> Difference {
        Difference {
            quality,
            reference: 0.0,
            candidate: 0.0,
            amount,
        }
    }
}
