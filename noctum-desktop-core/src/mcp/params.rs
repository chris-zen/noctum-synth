//! Parameters as MCP tools name and show them, by the [`ParamTable`] of an instrument.
//!
//! Tools address parameters by [`ParamSpec::key`]. Values may be numbers, booleans
//! (toggles) or choice labels. Each is checked and clamped here, before anything
//! changes: what is wrong is an error that says what would have been right.

use serde_json::{Map, Value, json};

use noctum_core::param::{ParamKind, ParamSpec, ParamTable};

use crate::mcp::round_sig;

/// A parameter value parsed from a tool call.
#[derive(Debug, Clone, Copy)]
pub struct ParsedValue {
    pub spec: &'static ParamSpec,
    pub value: f32,
    /// True when the requested number was outside the range and was clamped.
    pub clamped: bool,
}

/// Parses `{key: value}` pairs, collecting every problem instead of stopping at the first.
pub fn parse_params(
    table: &ParamTable,
    params: &Map<String, Value>,
) -> Result<Vec<ParsedValue>, String> {
    let mut parsed = Vec::with_capacity(params.len());
    let mut errors = Vec::new();
    for (key, raw) in params {
        match parse_param(table, key, raw) {
            Ok(value) => parsed.push(value),
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        Ok(parsed)
    } else {
        Err(errors.join("; "))
    }
}

fn parse_param(table: &ParamTable, key: &str, raw: &Value) -> Result<ParsedValue, String> {
    let spec = table
        .from_key(key)
        .filter(|spec| !spec.hidden)
        .ok_or_else(|| unknown_param_message(table, key))?;
    let requested = match (spec.kind, raw) {
        (_, Value::Number(number)) => number
            .as_f64()
            .map(|number| number as f32)
            .ok_or_else(|| format!("{key}: not a finite number"))?,
        (ParamKind::Toggle, Value::Bool(flag)) => f32::from(*flag),
        (ParamKind::Toggle, Value::String(text)) => parse_toggle(text)
            .ok_or_else(|| format!("{key}: expected true/false or on/off, got {text:?}"))?,
        (ParamKind::Choice { .. }, Value::String(text)) => choice_index(spec, text)
            .map(|index| index as f32)
            .ok_or_else(|| {
                format!(
                    "{key}: unknown choice {text:?}; options are {}",
                    choice_labels(spec).join(", ")
                )
            })?,
        (ParamKind::Continuous(_), Value::String(text)) => text
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("{key}: expected a number, got {text:?}"))?,
        _ => return Err(format!("{key}: unsupported value {raw}")),
    };
    if !requested.is_finite() {
        return Err(format!("{key}: value must be finite"));
    }
    let value = spec.clamp(requested);
    let clamped = matches!(spec.kind, ParamKind::Continuous(_))
        && (value - requested).abs() > f32::EPSILON * requested.abs().max(1.0);
    Ok(ParsedValue {
        spec,
        value,
        clamped,
    })
}

/// Value as a tool shows it: bools for toggles, labels for choices, rounded numbers.
pub fn display_value(spec: &ParamSpec, value: f32) -> Value {
    match spec.kind {
        ParamKind::Toggle => Value::Bool(value >= 0.5),
        ParamKind::Choice { .. } => spec
            .choice_label(value.max(0.0).round() as usize)
            .map_or_else(|| json!(value), |label| json!(label)),
        ParamKind::Continuous(_) => json!(round_sig(value)),
    }
}

/// Every parameter that is not hidden by group, for `describe_synth`, optionally
/// limited to some groups.
pub fn catalogue(
    table: &ParamTable,
    groups: Option<&[&'static str]>,
    default: impl Fn(&ParamSpec) -> f32,
) -> Value {
    let mut by_group: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for spec in table.specs() {
        if spec.hidden || groups.is_some_and(|groups| !groups.contains(&spec.group)) {
            continue;
        }
        let entry = param_entry(spec, default(spec));
        match by_group.iter_mut().find(|(group, _)| *group == spec.group) {
            Some((_, entries)) => entries.push(entry),
            None => by_group.push((spec.group, vec![entry])),
        }
    }
    Value::Object(
        by_group
            .into_iter()
            .map(|(group, entries)| (group.to_owned(), Value::Array(entries)))
            .collect(),
    )
}

/// Parses the keys of groups, however they are spelled.
pub fn parse_groups(table: &ParamTable, keys: &[String]) -> Result<Vec<&'static str>, String> {
    let groups = all_groups(table);
    keys.iter()
        .map(|key| {
            groups
                .iter()
                .copied()
                .find(|group| normalize(group) == normalize(key))
                .ok_or_else(|| format!("Unknown group {key:?}; options are {}", groups.join(", ")))
        })
        .collect()
}

/// Lowercase alphanumerics only, so `Osc 1 Freq`, `osc1_freq`, and `OSC1FREQ` match.
pub fn normalize(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The group keys in panel order.
fn all_groups(table: &ParamTable) -> Vec<&'static str> {
    let mut groups: Vec<&'static str> = Vec::new();
    for spec in table.specs() {
        if !groups.contains(&spec.group) {
            groups.push(spec.group);
        }
    }
    groups
}

fn param_entry(spec: &ParamSpec, default: f32) -> Value {
    let mut entry = Map::new();
    entry.insert("key".into(), json!(spec.key));
    match spec.kind {
        ParamKind::Continuous(unit) => {
            entry.insert(
                "range".into(),
                json!([round_sig(spec.min), round_sig(spec.max)]),
            );
            if !unit.symbol().is_empty() {
                entry.insert("unit".into(), json!(unit.symbol()));
            }
        }
        ParamKind::Toggle => {
            entry.insert("type".into(), json!("bool"));
        }
        ParamKind::Choice { .. } => {
            entry.insert("choices".into(), json!(choice_labels(spec)));
        }
    }
    entry.insert("default".into(), display_value(spec, default));
    entry.insert("about".into(), json!(spec.description));
    Value::Object(entry)
}

fn choice_index(spec: &ParamSpec, text: &str) -> Option<usize> {
    spec.choice_index(text).or_else(|| {
        let wanted = normalize(text);
        (0..spec.choice_count()).find(|&index| {
            spec.choice_label(index)
                .is_some_and(|label| normalize(label) == wanted)
        })
    })
}

fn choice_labels(spec: &ParamSpec) -> Vec<&'static str> {
    (0..spec.choice_count())
        .filter_map(|index| spec.choice_label(index))
        .collect()
}

fn parse_toggle(text: &str) -> Option<f32> {
    match normalize(text).as_str() {
        "true" | "on" | "yes" | "1" => Some(1.0),
        "false" | "off" | "no" | "0" => Some(0.0),
        _ => None,
    }
}

fn unknown_param_message(table: &ParamTable, key: &str) -> String {
    let wanted = normalize(key);
    let suggestions: Vec<&str> = table
        .specs()
        .iter()
        .filter(|spec| !spec.hidden)
        .filter(|spec| {
            let candidate = normalize(spec.key);
            candidate.contains(&wanted) || wanted.contains(&candidate)
        })
        .map(|spec| spec.key)
        .take(5)
        .collect();
    if suggestions.is_empty() {
        format!("Unknown parameter {key:?}; call describe_synth for the list")
    } else {
        format!(
            "Unknown parameter {key:?}; did you mean {}?",
            suggestions.join(", ")
        )
    }
}
