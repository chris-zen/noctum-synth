//! What a client reads about Hesper before it makes sounds. None of it depends
//! on the live patch.

use serde_json::{Value, json};

use noctum_core::dsp::FilterType;
use noctum_hesper::instrument::{ModDestination, ModSource};

use crate::mcp::{
    params::{catalogue, parse_groups},
    semantics::semantics,
};

/// Recipes, served as a resource.
pub const SOUND_DESIGN_GUIDE: &str = include_str!("sound_design_guide.md");
/// First thing `describe_synth` says, so the rules are read before values are set.
const START_HERE: &str = "Read `semantics` before setting values: it gives the units and depth \
    scales (LFO and matrix depths are in semitones, not percentages), LFO polarity, what each \
    effect parameter does, the sequencer rules and the init patch. Call describe_synth without \
    groups to get it. The same rules as text are in synth://guide/semantics; recipes are in \
    synth://guide/sound-design.";

/// The parameters with their ranges and meaning. Without `groups` all of them, and
/// the rules and the names that the tools take.
pub fn describe(groups: Option<&[String]>) -> Result<Value, String> {
    let groups = groups.map(parse_groups).transpose()?;
    let mut description = json!({
        "start_here": START_HERE,
        "parameters": catalogue(groups.as_deref()),
    });
    if groups.is_some() {
        return Ok(description);
    }
    description["semantics"] = semantics();
    description["modulation_sources"] = names(ModSource::ALL.iter().map(|source| source.name()));
    description["modulation_destinations"] = names(
        ModDestination::ALL
            .iter()
            .map(|destination| destination.name()),
    );
    description["dedicated_modulation_slots"] =
        json!(["mod_wheel", "pressure", "breath", "velocity", "footswitch"]);
    description["layer_modes"] = json!(["normal", "stack", "split"]);
    let models = FilterType::ALL
        .iter()
        .filter(|model| model.is_implemented());
    description["filter_models"] = names(models.map(|model| model.name()));
    description["notes"] = json!(
        "Note names use C3 = middle C = MIDI 60. Envelope times are seconds, cutoff is Hz, \
         oscillator frequency is a note index (24 = no transposition with key tracking on). \
         Modulation depths are in semitones: see semantics."
    );
    Ok(description)
}

/// Every parameter by group, as in [`describe`].
pub fn parameters() -> Value {
    catalogue(None)
}

fn names<'a>(names: impl Iterator<Item = &'a str>) -> Value {
    names.collect::<Vec<_>>().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_states_the_rules_agents_got_wrong() {
        for phrase in [
            "0.08 is about 10 semitones",
            "Reverse Saw starts at 1 and falls",
            "the feedback is soft-clipped",
            "left and right are summed to mono",
            "Sequencer notes do not glide",
            "`hard_sync` restarts oscillator 1 every time oscillator 2",
            "C3 = middle C = MIDI 60",
            "`effect_clock_sync` only affects the three delays",
            "\"Noise\" and \"Audio Out\" always produce zero",
            "`master_volume` comes after the limiter",
        ] {
            assert!(
                SOUND_DESIGN_GUIDE.contains(phrase),
                "guide lacks {phrase:?}"
            );
        }
    }
}
