//! Turns what a client wrote into operations of Hesper.
//!
//! Every name and number of an [`McpOp`] is checked here, before anything
//! changes: what is wrong is an error that says what would have been right.

use serde_json::{Map, Value, json};

use noctum_core::dsp::FilterType;
use noctum_desktop_core::mcp::{
    notes::parse_note,
    op::{ArpeggiatorInput, LayerSetupInput, McpOp, McpReply},
};
use noctum_hesper::instrument::{LayerId, LayerMode, ModDestination, ModSource};

use crate::mcp::{
    op::{HesperOp, LayerChoice, LayerSetup},
    params::{parse_groups, parse_mod_destination, parse_mod_source, parse_params, parse_route},
    render::RenderSnapshot,
    sequence::{SequenceEdit, build_gated_tracks, build_poly, parse_gated_mode},
};

/// What Hesper answers, with its own snapshots.
pub type Reply = McpReply<RenderSnapshot>;

/// Answers `op` with what `run` answers to the operations it comes down to. If
/// something in `op` is wrong, none is run.
pub fn answer(
    op: McpOp,
    mut run: impl FnMut(HesperOp) -> Result<Reply, String>,
) -> Result<Reply, String> {
    let (op, buffer) = match op {
        McpOp::InBuffer { buffer, op } => (*op, Some(buffer)),
        op => (op, None),
    };
    let mut run = |op| match buffer.clone() {
        Some(buffer) => run(HesperOp::InBuffer {
            buffer,
            op: Box::new(op),
        }),
        None => run(op),
    };
    let op = match op {
        McpOp::GetPatch { layer, groups } => HesperOp::GetPatch {
            layer: layer.as_deref().map(parse_layer).transpose()?,
            groups: groups.as_deref().map(parse_groups).transpose()?,
        },
        McpOp::SetParams { layer, params } => {
            let layer = layer_or_edit(layer.as_deref())?;
            let parsed = parse_params(&params)?;
            let clamped: Vec<&str> = parsed
                .iter()
                .filter(|value| value.clamped)
                .map(|value| value.id.spec().key)
                .collect();
            let values = parsed.iter().map(|value| (value.id, value.value)).collect();
            let mut reply = run(HesperOp::SetParams { layer, values })?;
            if let McpReply::Json(applied) = &mut reply
                && !clamped.is_empty()
            {
                applied["clamped"] = json!(clamped);
            }
            return Ok(reply);
        }
        McpOp::SetLayerSetup(setup) => HesperOp::SetLayerSetup(layer_setup(&setup)?),
        McpOp::InitPatch { layer } => HesperOp::InitPatch {
            layer: layer.as_deref().map(parse_layer).transpose()?,
        },
        McpOp::ListPatches {
            filter,
            folder,
            recursive,
        } => HesperOp::ListPatches {
            filter,
            folder,
            recursive,
        },
        McpOp::LoadPatch { name } => HesperOp::LoadPatch { name },
        McpOp::NewPatch {
            name,
            from_current,
            tone_only,
        } => HesperOp::NewPatch {
            name,
            from_current,
            tone_only,
        },
        McpOp::SavePatch { name, overwrite } => HesperOp::SavePatch { name, overwrite },
        McpOp::CreateFolder { path } => HesperOp::CreateFolder { path },
        McpOp::MovePatch { from, to } => HesperOp::MovePatch { from, to },
        McpOp::DeletePatch { name } => HesperOp::DeletePatch { name },
        McpOp::GetModulation { layer } => {
            let reply = run(HesperOp::GetPatch {
                layer: Some(layer_or_edit(layer.as_deref())?),
                groups: None,
            })?;
            return Ok(match reply {
                McpReply::Json(patch) => McpReply::Json(routes_of(&patch)),
                other => other,
            });
        }
        McpOp::SetModulation {
            layer,
            slot,
            source,
            destination,
            amount,
        } => HesperOp::SetModulation {
            layer: layer_or_edit(layer.as_deref())?,
            route: parse_route(&slot)?,
            source: match source.as_deref() {
                Some(source) => parse_mod_source(source)?,
                None => ModSource::Off,
            },
            destination: parse_mod_destination(&destination)?,
            amount,
        },
        McpOp::ClearModulation { layer, slot } => HesperOp::SetModulation {
            layer: layer_or_edit(layer.as_deref())?,
            route: parse_route(&slot)?,
            source: ModSource::Off,
            destination: ModDestination::Off,
            amount: 0.0,
        },
        McpOp::SetArpeggiator { layer, arpeggiator } => {
            let layer = layer_or_edit(layer.as_deref())?;
            let params = arpeggiator_params(arpeggiator);
            if params.is_empty() {
                return Err("Nothing to change".to_owned());
            }
            set_params(layer, &params)?
        }
        McpOp::GetSequence { layer } => HesperOp::GetSequence {
            layer: layer_or_edit(layer.as_deref())?,
        },
        McpOp::SetSequence {
            layer,
            steps,
            bpm,
            clock_divide,
        } => {
            let layer = layer_or_edit(layer.as_deref())?;
            let poly = build_poly(&steps)?;
            let tempo = tempo_params(bpm, clock_divide);
            // Steps take the clock division that the layer has by then.
            if !tempo.is_empty() {
                run(set_params(layer, &tempo)?)?;
            }
            HesperOp::EditSequence {
                layer,
                edit: SequenceEdit::Poly(Box::new(poly)),
            }
        }
        McpOp::SetGatedSequence {
            layer,
            mode,
            tracks,
        } => HesperOp::EditSequence {
            layer: layer_or_edit(layer.as_deref())?,
            edit: SequenceEdit::Gated {
                mode: mode.as_deref().map(parse_gated_mode).transpose()?,
                tracks: build_gated_tracks(&tracks)?,
            },
        },
        McpOp::ClearSequence { layer, sequencer } => HesperOp::EditSequence {
            layer: layer_or_edit(layer.as_deref())?,
            edit: match sequencer.trim().to_ascii_lowercase().as_str() {
                "polyphonic" | "poly" => SequenceEdit::ClearPoly,
                "gated" => SequenceEdit::ClearGated,
                other => {
                    return Err(format!(
                        "sequencer must be \"polyphonic\" or \"gated\", got {other:?}"
                    ));
                }
            },
        },
        McpOp::Transport { layer, command } => HesperOp::Transport {
            layer: layer.as_deref().map(parse_layer).transpose()?,
            command,
        },
        McpOp::NoteOn { note, velocity } => HesperOp::NoteOn { note, velocity },
        McpOp::NoteOff { note } => HesperOp::NoteOff { note },
        McpOp::AllNotesOff => HesperOp::AllNotesOff,
        McpOp::Snapshot { source } => HesperOp::Snapshot { source },
        McpOp::NewBuffer { from, tone_only } => HesperOp::NewBuffer { from, tone_only },
        McpOp::ApplyBuffer { buffer, label } => HesperOp::ApplyBuffer { buffer, label },
        McpOp::InBuffer { .. } => return Err("A buffer holds no other buffers".to_owned()),
    };
    run(op)
}

fn set_params(layer: LayerChoice, params: &Map<String, Value>) -> Result<HesperOp, String> {
    let parsed = parse_params(params)?;
    let values = parsed.iter().map(|value| (value.id, value.value)).collect();
    Ok(HesperOp::SetParams { layer, values })
}

fn arpeggiator_params(input: ArpeggiatorInput) -> Map<String, Value> {
    let mut params = tempo_params(input.bpm, input.clock_divide);
    if let Some(enabled) = input.enabled {
        params.insert("arp_enabled".into(), json!(enabled));
    }
    if let Some(mode) = input.mode {
        params.insert("arp_mode".into(), json!(mode));
    }
    if let Some(octaves) = input.octaves {
        params.insert("arp_range".into(), json!(f32::from(octaves) - 1.0));
    }
    if let Some(repeats) = input.repeats {
        params.insert("arp_repeats".into(), json!(f32::from(repeats) - 1.0));
    }
    if let Some(hold) = input.hold {
        params.insert("arp_hold".into(), json!(hold));
    }
    params
}

fn tempo_params(bpm: Option<f32>, clock_divide: Option<String>) -> Map<String, Value> {
    let mut params = Map::new();
    if let Some(bpm) = bpm {
        params.insert("bpm".into(), json!(bpm));
    }
    if let Some(division) = clock_divide {
        params.insert("clock_divide".into(), json!(division));
    }
    params
}

/// The routes of the only layer in an answer to [`HesperOp::GetPatch`].
fn routes_of(patch: &Value) -> Value {
    let routes = patch["layers"]
        .as_object()
        .and_then(|layers| layers.values().next())
        .map(|layer| layer["modulation"].clone())
        .unwrap_or_else(|| json!([]));
    json!({ "routes": routes })
}

fn layer_setup(input: &LayerSetupInput) -> Result<LayerSetup, String> {
    if input.layers.is_some() || !input.zones.is_empty() {
        return Err(
            "Hesper has layers A and B, set by mode and split_point; leave out layers and zones"
                .into(),
        );
    }
    Ok(LayerSetup {
        mode: input
            .mode
            .as_deref()
            .map(|mode| match mode.trim().to_ascii_lowercase().as_str() {
                "normal" | "single" => Ok(LayerMode::Normal),
                "stack" => Ok(LayerMode::Stack),
                "split" => Ok(LayerMode::Split),
                other => Err(format!(
                    "mode must be \"normal\", \"stack\" or \"split\", got {other:?}"
                )),
            })
            .transpose()?,
        split_point: input.split_point.as_ref().map(parse_note).transpose()?,
        edit_layer: input
            .edit_layer
            .as_deref()
            .map(|layer| match parse_layer(layer)? {
                LayerChoice::B => Ok::<_, String>(LayerId::B),
                LayerChoice::A | LayerChoice::Edit => Ok(LayerId::A),
            })
            .transpose()?,
        filter_type: input
            .filter_model
            .as_deref()
            .map(|name| {
                FilterType::ALL
                    .into_iter()
                    .find(|model| model.name().eq_ignore_ascii_case(name.trim()))
                    .ok_or_else(|| format!("Unknown filter model {name:?}; see describe_synth"))
            })
            .transpose()?,
        master_volume: input.master_volume,
    })
}

fn layer_or_edit(layer: Option<&str>) -> Result<LayerChoice, String> {
    layer.map_or(Ok(LayerChoice::Edit), parse_layer)
}

fn parse_layer(text: &str) -> Result<LayerChoice, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "a" => Ok(LayerChoice::A),
        "b" => Ok(LayerChoice::B),
        "" | "edit" | "current" => Ok(LayerChoice::Edit),
        _ => Err(format!("layer must be \"A\" or \"B\", got {text:?}")),
    }
}

#[cfg(test)]
mod tests {
    use noctum_desktop_core::mcp::op::PolyStepInput;

    use super::*;

    #[test]
    fn layers_parse_case_insensitively() {
        assert_eq!(parse_layer("a").unwrap(), LayerChoice::A);
        assert_eq!(parse_layer("B").unwrap(), LayerChoice::B);
        assert_eq!(parse_layer("edit").unwrap(), LayerChoice::Edit);
        assert!(parse_layer("C").is_err());
    }

    #[test]
    fn layer_setup_parses_notes_and_modes() {
        let setup = layer_setup(&LayerSetupInput {
            mode: Some("Split".into()),
            split_point: Some(json!("C3")),
            ..LayerSetupInput::default()
        })
        .unwrap();
        assert_eq!(setup.split_point, Some(60));
        assert!(
            layer_setup(&LayerSetupInput {
                mode: Some("triple".into()),
                ..LayerSetupInput::default()
            })
            .is_err()
        );
    }

    #[test]
    fn a_sequence_with_a_tempo_is_two_operations_in_the_buffer() {
        let ran = operations_of(sequence(Some(98.0))).unwrap();
        assert_eq!(ran, ["buf1 set_params", "buf1 set_sequence"]);
        let ran = operations_of(sequence(None)).unwrap();
        assert_eq!(ran, ["buf1 set_sequence"]);
    }

    #[test]
    fn nothing_runs_when_a_part_is_wrong() {
        let McpOp::SetSequence { layer, steps, .. } = sequence(None) else {
            unreachable!()
        };
        let error = operations_of(McpOp::SetSequence {
            layer,
            steps,
            bpm: Some(98.0),
            clock_divide: Some("often".into()),
        })
        .unwrap_err();
        assert!(error.starts_with("clock_divide"), "{error}");
    }

    fn sequence(bpm: Option<f32>) -> McpOp {
        McpOp::SetSequence {
            layer: None,
            steps: vec![PolyStepInput::default()],
            bpm,
            clock_divide: None,
        }
    }

    /// What `op` runs on a buffer, or the error if it runs nothing.
    fn operations_of(op: McpOp) -> Result<Vec<String>, String> {
        let mut ran = Vec::new();
        let op = McpOp::InBuffer {
            buffer: "buf1".into(),
            op: Box::new(op),
        };
        let result = answer(op, |op| {
            let HesperOp::InBuffer { buffer, .. } = &op else {
                panic!("not in the buffer: {op:?}");
            };
            ran.push(format!("{buffer} {}", op.tool()));
            Ok(McpReply::Json(Value::Null))
        });
        if result.is_err() {
            assert!(ran.is_empty(), "{ran:?}");
        }
        result.map(|_| ran)
    }
}
