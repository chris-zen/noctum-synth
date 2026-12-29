//! What a client reads about Talos before it makes sounds. None of it depends on
//! the live program.

use serde_json::{Value, json};

use noctum_desktop_core::mcp::params;
use noctum_talos::{FACTORY_SOUNDS, Kit, Model, PARAMS, ParamId, Style};

use crate::mcp::sequence;

/// What the parameters mean and how they work together, served as a resource.
pub const SEMANTICS_GUIDE: &str = include_str!("guide.md");
/// Recipes, served as a resource.
pub const SOUND_DESIGN_GUIDE: &str = include_str!("sound_design_guide.md");

/// Bumped when a rule of [`SEMANTICS_GUIDE`] changes meaning, so clients can tell.
const SEMANTICS_VERSION: u32 = 1;

/// First thing `describe_synth` says. The descriptions of the tools are the same for
/// every instrument, with names and depths of another one.
const START_HERE: &str = "Talos is a drum synth of 8 equal voices. Each plays any of 13 drum \
    models, chosen with voice_1_model to voice_8_model, and is hit by its own MIDI note, \
    voice_1_note to voice_8_note: get_patch tells them, and play_note, render_preview and \
    set_sequence take them. There are no layers, modulation routes or arpeggiator. Read \
    `semantics` before setting values, and `models` for what Shape and the two own knobs of each \
    do. The parameter names, depths and layers in the descriptions of the tools are examples from \
    another synth; what is said here counts. Call describe_synth without groups to get it all. \
    Recipes are in synth://guide/sound-design.";

/// The parameters with their ranges and meaning. Without `groups` all of them, and
/// the rules and the names that the tools take.
pub fn describe(groups: Option<&[String]>) -> Result<Value, String> {
    let groups = groups
        .map(|groups| params::parse_groups(&PARAMS, groups))
        .transpose()?;
    let mut description = json!({
        "start_here": START_HERE,
        "parameters": catalogue(groups.as_deref()),
    });
    if groups.is_some() {
        return Ok(description);
    }
    description["semantics"] = json!({
        "version": SEMANTICS_VERSION,
        "rules": SEMANTICS_GUIDE,
    });
    description["models"] = json!(Model::ALL.map(model_json));
    description["tools"] = json!({
        "sequencer": "set_sequence writes hits of any voices a step, and set_gated_sequence up \
            to 4 tracks that move parameters; both play together in the selected pattern",
        "track_destinations": sequence::target_keys(),
    });
    description["notes"] = json!(
        "Note names use C3 = middle C = MIDI 60. Most parameters go from 0 to 1; what that is in \
         seconds or Hz is in their descriptions."
    );
    Ok(description)
}

/// Every parameter by group, as in [`describe`].
pub fn parameters() -> Value {
    catalogue(None)
}

fn catalogue(groups: Option<&[&'static str]>) -> Value {
    let init = Kit::default();
    params::catalogue(&PARAMS, groups, |spec| {
        let id = ParamId::from_index(spec.index).expect("a spec of Talos's own table");
        init.param(id)
    })
}

/// A model with its factory sounds, as good places to start from.
fn model_json(model: Model) -> Value {
    let sounds = FACTORY_SOUNDS.iter().filter(|sound| sound.model == model);
    let sounds = sounds.map(|sound| {
        let knobs = sound.knobs;
        json!({
            "name": sound.name,
            "tune": knobs.tune,
            "decay": knobs.decay,
            "color": knobs.color,
            "shape": knobs.shape,
            "own_1": knobs.own[0],
            "own_2": knobs.own[1],
        })
    });
    json!({
        "model": model.label(),
        "style": match model.style() {
            Style::Analog => "analog",
            Style::Modal => "modal",
            Style::Particle => "particle",
        },
        "own_1": model.own_knobs()[0],
        "own_2": model.own_knobs()[1],
        "sounds": sounds.collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use noctum_talos::FACTORY_KITS;

    use super::*;

    /// The words in backticks are keys, models or factory kits. N is the number of a
    /// voice.
    #[test]
    fn the_guides_name_what_there_is() {
        for guide in [SEMANTICS_GUIDE, SOUND_DESIGN_GUIDE] {
            let words = guide.split('`').skip(1).step_by(2);
            let mut found = 0;
            for word in words {
                let key = word.replace("voice_N", "voice_1");
                let is_key = ParamId::all().any(|id| id.spec().key == key);
                let is_model = Model::ALL.iter().any(|model| model.label() == word);
                let kit = word.strip_prefix("Factory/");
                let is_kit = kit.is_some_and(|name| FACTORY_KITS.iter().any(|k| k.name == name));
                assert!(is_key || is_model || is_kit, "{word}");
                found += 1;
            }
            assert!(found > 10);
        }
    }

    #[test]
    fn a_description_of_some_groups_has_their_parameters_only() {
        let described = describe(Some(&["Voice_3".to_owned()])).unwrap();
        let groups = described["parameters"].as_object().unwrap();
        assert_eq!(groups.keys().collect::<Vec<_>>(), ["voice_3"]);
        assert!(described.get("semantics").is_none());
        assert!(describe(Some(&["filter".to_owned()])).is_err());
        assert_eq!(describe(None).unwrap()["models"][12]["own_2"], "Shell");
    }
}
