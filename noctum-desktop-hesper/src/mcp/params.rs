//! JSON views of parameters, patches, and modulation for MCP tools.
//!
//! What is the same for every instrument is in [`noctum_desktop_core::mcp::params`].

use serde_json::{Map, Value, json};

use noctum_desktop_core::mcp::{params, params::normalize, round_sig};
use noctum_hesper::instrument::{
    DedicatedModSource, LayerPatch, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, ModRoute,
    ModSource, PARAMS, ParamId, ParamSpec,
};

pub use noctum_desktop_core::mcp::params::display_value;

/// A parameter value parsed from a tool call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParsedValue {
    pub id: ParamId,
    pub value: f32,
    /// True when the requested number was outside the range and was clamped.
    pub clamped: bool,
}

/// Parses `{key: value}` pairs, collecting every problem instead of stopping at the first.
pub fn parse_params(params: &Map<String, Value>) -> Result<Vec<ParsedValue>, String> {
    let parsed = params::parse_params(&PARAMS, params)?;
    Ok(parsed.into_iter().map(ParsedValue::of).collect())
}

impl ParsedValue {
    fn of(parsed: params::ParsedValue) -> Self {
        Self {
            id: param_id(parsed.spec),
            value: parsed.value,
            clamped: parsed.clamped,
        }
    }
}

/// Every visible parameter of `layer`, keyed by parameter key, optionally limited to groups.
pub fn layer_params(layer: &LayerPatch, groups: Option<&[&'static str]>) -> Map<String, Value> {
    let mut values = Map::new();
    layer.for_each_param(|id, value| {
        let spec = id.spec();
        if spec.hidden || groups.is_some_and(|groups| !groups.contains(&spec.group)) {
            return;
        }
        values.insert(spec.key.to_owned(), display_value(spec, value));
    });
    values
}

/// Active modulation routes of `layer`.
pub fn modulation_routes(layer: &LayerPatch) -> Vec<Value> {
    let mut routes = Vec::new();
    layer.for_each_modulation(|route, slot| {
        let active = slot.destination != ModDestination::Off
            && (matches!(route, ModRoute::Dedicated(_)) || slot.source != ModSource::Off);
        if active {
            routes.push(json!({
                "slot": route_name(route),
                "source": slot.source.name(),
                "destination": slot.destination.name(),
                "amount": round_sig(slot.amount),
            }));
        }
    });
    routes
}

/// Name of a route as tools accept it: `1`–`8` for free slots, the source for dedicated ones.
pub fn route_name(route: ModRoute) -> Value {
    match route {
        ModRoute::Free(index) => json!(index + 1),
        ModRoute::Dedicated(source) => json!(dedicated_key(source)),
    }
}

/// Parses a slot number (`1`–`8`) or a dedicated source name.
pub fn parse_route(raw: &Value) -> Result<ModRoute, String> {
    let slots = MOD_MATRIX_FREE_SLOT_COUNT;
    if let Some(number) = raw.as_u64().or_else(|| raw.as_str()?.trim().parse().ok()) {
        let number = number as usize;
        return if (1..=slots).contains(&number) {
            Ok(ModRoute::Free(number - 1))
        } else {
            Err(format!("Modulation slot must be 1-{slots}, got {number}"))
        };
    }
    let text = raw.as_str().unwrap_or_default();
    DedicatedModSource::ALL
        .into_iter()
        .find(|source| {
            normalize(dedicated_key(*source)) == normalize(text)
                || normalize(source.name()) == normalize(text)
        })
        .map(ModRoute::Dedicated)
        .ok_or_else(|| {
            format!(
                "Unknown modulation slot {raw}; use 1-{slots} or one of {}",
                DedicatedModSource::ALL.map(dedicated_key).join(", ")
            )
        })
}

pub fn parse_mod_source(text: &str) -> Result<ModSource, String> {
    ModSource::ALL
        .into_iter()
        .find(|source| normalize(source.name()) == normalize(text))
        .ok_or_else(|| {
            format!(
                "Unknown modulation source {text:?}; options are {}",
                ModSource::ALL.map(ModSource::name).join(", ")
            )
        })
}

pub fn parse_mod_destination(text: &str) -> Result<ModDestination, String> {
    ModDestination::ALL
        .into_iter()
        .find(|destination| normalize(destination.name()) == normalize(text))
        .ok_or_else(|| {
            format!(
                "Unknown modulation destination {text:?}; options are {}",
                ModDestination::ALL.map(ModDestination::name).join(", ")
            )
        })
}

/// Parameter catalogue for `describe_synth`, optionally limited to some groups.
pub fn catalogue(groups: Option<&[&'static str]>) -> Value {
    params::catalogue(&PARAMS, groups, |spec| param_id(spec).default_value())
}

/// Parses group keys such as `filter` or `lfo_1`.
pub fn parse_groups(keys: &[String]) -> Result<Vec<&'static str>, String> {
    params::parse_groups(&PARAMS, keys)
}

fn param_id(spec: &ParamSpec) -> ParamId {
    ParamId::from_index(spec.index).expect("a spec of Hesper's own table")
}

fn dedicated_key(source: DedicatedModSource) -> &'static str {
    match source {
        DedicatedModSource::ModWheel => "mod_wheel",
        DedicatedModSource::Pressure => "pressure",
        DedicatedModSource::Breath => "breath",
        DedicatedModSource::Velocity => "velocity",
        DedicatedModSource::Footswitch => "footswitch",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use noctum_hesper::instrument::{
        ArpParam, DedicatedModSource, FilterParam, LayerPatch, ModDestination, ModRoute, ModSource,
        ParamId,
    };

    use crate::mcp::params::{
        ParsedValue, catalogue, display_value, layer_params, modulation_routes, parse_groups,
        parse_mod_destination, parse_mod_source, parse_params, parse_route,
    };

    #[test]
    fn hard_sync_is_described_as_oscillator_two_resetting_oscillator_one() {
        let about = about("mixer", "hard_sync");
        assert!(
            about.contains("Restarts oscillator 1 every time oscillator 2"),
            "{about}"
        );
        assert!(about.contains("osc2_enabled"), "{about}");
        assert!(!about.contains("oscillator 2 from oscillator 1"), "{about}");
    }

    #[test]
    fn descriptions_carry_the_numbers_needed_to_choose_values() {
        for (group, key, phrase) in [
            ("lfo_1", "lfo1_depth", "127 semitones"),
            ("lfo_1", "lfo1_waveform", "Reverse Saw (falls from 1)"),
            ("lfo_1", "lfo1_key_sync", "sequencer"),
            ("lfo_1", "lfo1_sync_division", "one cycle every 32 steps"),
            ("oscillator_2", "osc2_enabled", "off in the init patch"),
            ("effects", "effect_clock_sync", "three delays"),
            ("effects", "effect_mix", "not a send level"),
            ("effects", "effect_param2", "feedback for the delays"),
            ("amplifier", "program_volume", "master volume is separate"),
            ("filter", "filter_resonance", "0.71"),
        ] {
            let about = about(group, key);
            assert!(about.contains(phrase), "{key} lacks {phrase:?}: {about}");
        }
    }

    #[test]
    fn numbers_are_clamped_and_reported() {
        let parsed = parse_param("filter_resonance", &json!(1.5)).unwrap();
        assert_eq!(parsed.id, ParamId::Filter(FilterParam::Resonance));
        assert_eq!(parsed.value, 1.0);
        assert!(parsed.clamped);

        let parsed = parse_param("filter_cutoff", &json!(800)).unwrap();
        assert_eq!(parsed.value, 800.0);
        assert!(!parsed.clamped);
    }

    #[test]
    fn toggles_accept_bools_and_words() {
        assert_eq!(parse_param("arp_enabled", &json!(true)).unwrap().value, 1.0);
        assert_eq!(
            parse_param("arp_enabled", &json!("off")).unwrap().value,
            0.0
        );
        assert!(parse_param("arp_enabled", &json!("maybe")).is_err());
    }

    #[test]
    fn choices_accept_labels_loosely() {
        assert_eq!(
            parse_param("arp_mode", &json!("up/down")).unwrap().value,
            2.0
        );
        assert_eq!(
            parse_param("arp_mode", &json!("Assign")).unwrap().value,
            3.0
        );
        assert_eq!(
            parse_param("osc1_waveform", &json!("pulse")).unwrap().value,
            3.0
        );
        assert_eq!(
            parse_param("filter_poles", &json!("4 pole")).unwrap().value,
            1.0
        );
        let error = parse_param("arp_mode", &json!("sideways")).unwrap_err();
        assert!(error.contains("Up/Down"), "{error}");
    }

    #[test]
    fn unknown_and_hidden_keys_suggest_alternatives() {
        let error = parse_param("cutoff", &json!(100)).unwrap_err();
        assert!(error.contains("filter_cutoff"), "{error}");
        assert!(parse_param("vca_drive", &json!(0.5)).is_err());
    }

    #[test]
    fn batch_parsing_reports_every_error() {
        let mut params = Map::new();
        params.insert("nope".into(), json!(1));
        params.insert("bpm".into(), json!(120));
        params.insert("arp_mode".into(), json!("bad"));
        let error = parse_params(&params).unwrap_err();
        assert!(
            error.contains("nope") && error.contains("arp_mode"),
            "{error}"
        );
    }

    #[test]
    fn display_uses_labels_bools_and_rounding() {
        assert_eq!(
            display_value(ParamId::Arp(ArpParam::Mode).spec(), 4.0),
            json!("Random")
        );
        assert_eq!(
            display_value(ParamId::Arp(ArpParam::Hold).spec(), 1.0),
            json!(true)
        );
        assert_eq!(
            display_value(ParamId::Filter(FilterParam::Cutoff).spec(), 1234.5678),
            json!(1234.6)
        );
    }

    #[test]
    fn layer_params_round_trip_through_parse() {
        let mut layer = LayerPatch::default();
        layer.set_param(ParamId::Filter(FilterParam::Cutoff), 640.0);
        layer.set_param(ParamId::Arp(ArpParam::Mode), 3.0);
        let values = layer_params(&layer, None);
        let mut restored = LayerPatch::default();
        for parsed in parse_params(&values).unwrap() {
            restored.set_param(parsed.id, parsed.value);
        }
        assert_eq!(restored.filter.cutoff, 640.0);
        assert_eq!(restored.arp.mode, layer.arp.mode);
        assert!(!values.contains_key("vca_drive"));
    }

    #[test]
    fn groups_filter_params_and_catalogue() {
        let groups = parse_groups(&["filter".into(), "LFO 1".into()]).unwrap();
        assert_eq!(groups, ["filter", "lfo_1"]);
        let values = layer_params(&LayerPatch::default(), Some(&groups));
        assert!(values.contains_key("filter_cutoff") && values.contains_key("lfo1_rate"));
        assert!(!values.contains_key("osc1_level"));

        let catalogue = catalogue(Some(&groups));
        let object = catalogue.as_object().unwrap();
        assert_eq!(object.len(), 2);
        let cutoff = &object["filter"][0];
        assert_eq!(cutoff["key"], "filter_cutoff");
        assert_eq!(cutoff["unit"], "Hz");
        assert!(parse_groups(&["nope".into()]).is_err());
    }

    #[test]
    fn modulation_names_parse_and_render() {
        assert_eq!(parse_route(&json!(3)).unwrap(), ModRoute::Free(2));
        assert_eq!(parse_route(&json!("8")).unwrap(), ModRoute::Free(7));
        assert_eq!(
            parse_route(&json!("mod wheel")).unwrap(),
            ModRoute::Dedicated(DedicatedModSource::ModWheel)
        );
        assert!(parse_route(&json!(9)).is_err());
        assert_eq!(parse_mod_source("lfo1").unwrap(), ModSource::Lfo1);
        assert_eq!(
            parse_mod_destination("Osc 1 Freq").unwrap(),
            ModDestination::Osc1Frequency
        );
        assert!(parse_mod_destination("moon").is_err());

        let mut layer = LayerPatch::default();
        layer.set_modulation(
            ModRoute::Free(0),
            true,
            ModSource::Lfo2,
            ModDestination::Osc1Frequency,
            0.25,
        );
        let routes = modulation_routes(&layer);
        assert_eq!(
            routes,
            vec![
                json!({"slot": 1, "source": "LFO 2", "destination": "Osc 1 Freq", "amount": 0.25})
            ]
        );
        assert!(routes.iter().all(Value::is_object));
    }

    fn parse_param(key: &str, raw: &Value) -> Result<ParsedValue, String> {
        let params = Map::from_iter([(key.to_owned(), raw.clone())]);
        Ok(parse_params(&params)?[0])
    }

    fn about(group: &str, key: &str) -> String {
        catalogue(None)[group]
            .as_array()
            .unwrap_or_else(|| panic!("group {group} missing"))
            .iter()
            .find(|entry| entry["key"] == key)
            .unwrap_or_else(|| panic!("{key} missing"))["about"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}
