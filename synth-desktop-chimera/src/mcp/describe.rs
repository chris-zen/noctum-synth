//! What a client reads about Chimera before it makes sounds. None of it depends on
//! the live patch.

use serde_json::{Value, json};

use synth_chimera::{ModDestination, ModSource, PARAMS, ParamId, Patch};
use synth_desktop_core::mcp::params;

use crate::mcp::sequence;

/// What the parameters mean and how they work together, served as a resource.
pub const SEMANTICS_GUIDE: &str = include_str!("guide.md");
/// Recipes, served as a resource.
pub const SOUND_DESIGN_GUIDE: &str = include_str!("sound_design_guide.md");

/// Bumped when a rule of [`SEMANTICS_GUIDE`] changes meaning, so clients can tell.
const SEMANTICS_VERSION: u32 = 3;

/// First thing `describe_synth` says. The descriptions of the tools are the same for
/// every instrument, with names and depths of another one.
const START_HERE: &str = "Chimera is a synth of an exciter that sets a resonator in motion, \
    Mono or Poly (play_mode), with 1, 2 or 4 layers that play together, each a whole \
    sound with its zone of keys and MIDI channel (set_layer_setup). The layer argument of the \
    tools is \"1\" to \"4\"; left out, it is the one edited in the app. Read `semantics` before setting values: it says what the \
    macros do in each engine and how far a modulation route goes. The parameter names, depths and \
    layers in the descriptions of the tools are examples from another synth; what is said here \
    counts. Call describe_synth without groups to get it all. Recipes are in \
    synth://guide/sound-design.";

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
    description["modulation_sources"] = json!(ModSource::ALL.map(ModSource::name));
    description["modulation_destinations"] = json!(ModDestination::ALL.map(ModDestination::name));
    description["modulation_slots"] = json!("1-8, each with any source");
    description["tools"] = json!({
        "sequencer": "set_sequence writes one note a step, and set_gated_sequence up to 4 \
            tracks that move parameters; both play together in the selected pattern",
        "track_destinations": sequence::target_keys(),
        "layers": "set_layer_setup takes layers (1, 2 or 4), zones, edit_layer and \
            master_volume; 16 voices are shared equally between the layers, and the tempo is \
            one for all",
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
    let init = Patch::default();
    params::catalogue(&PARAMS, groups, |spec| {
        let id = ParamId::from_index(spec.index).expect("a spec of Chimera's own table");
        init.param(id)
    })
}

#[cfg(test)]
mod tests {
    use synth_chimera::{FACTORY_PATCHES, ParamId};

    use super::*;

    /// The words in backticks are keys or factory patches.
    #[test]
    fn the_recipes_name_what_there_is() {
        let words = SOUND_DESIGN_GUIDE.split('`').skip(1).step_by(2);
        let mut patches = 0;
        for word in words {
            let is_key = ParamId::ALL.iter().any(|id| id.spec().key == word);
            let path = word.strip_prefix("Factory/");
            let is_patch = path.is_some_and(|path| FACTORY_PATCHES.iter().any(|p| p.path == path));
            patches += usize::from(is_patch);
            assert!(is_key || is_patch, "{word}");
        }
        assert!(patches > 5);
    }

    #[test]
    fn a_description_of_some_groups_has_their_parameters_only() {
        let described = describe(Some(&["Envelope".to_owned()])).unwrap();
        let groups = described["parameters"].as_object().unwrap();
        assert_eq!(groups.keys().collect::<Vec<_>>(), ["envelope"]);
        assert!(described.get("semantics").is_none());
        let refused = describe(Some(&["filter".to_owned()])).unwrap_err();
        assert!(refused.contains("exciter, resonator"), "{refused}");
    }
}
