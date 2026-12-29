//! Answers the tools of the app's MCP server on the UI thread.
//!
//! What an operation names is checked before anything changes, and an error says what
//! would have been right. What Talos lacks it refuses, with what to do instead.
//!
//! An edit is made to a copy of a program, the live one or that of a buffer. What it
//! changed goes to the engine if it was the live one, as if knobs had been turned.

use serde_json::{Map, Value, json};

use noctum_core::param::ParamSpec;
use noctum_desktop_core::mcp::{
    BULK_EDIT_THRESHOLD, FALLBACK_SAMPLE_RATE,
    buffers::{Buffer, Buffers},
    library::LibraryTools,
    notes::note_name,
    op::{BufferFrom, LayerSetupInput, McpOp, McpReply, PatchSource, TransportCommand},
    params::{display_value, normalize, parse_groups, parse_params},
    round_sig,
};
use noctum_talos::{Kit, PARAMS, ParamId, Program, VoiceParam};

use crate::{
    mcp::{render::RenderSnapshot, sequence},
    output::Control,
    patch_format::TalosPatches,
};

const NO_LAYERS: &str = "Talos has no layers: its 8 voices are one kit. Leave out layer.";
const ONLY_THE_VOLUME: &str = "Talos has no layers, zones or filter models; of set_layer_setup it \
    takes master_volume only";
const NO_MODULATION: &str = "Talos has no modulation routes: move a parameter with a track of \
    set_gated_sequence.";
const NO_ARPEGGIATOR: &str = "Talos has no arpeggiator: write the hits with set_sequence, and set \
    bpm with set_params.";
const NOT_IN_A_BUFFER: &str = "That tool works on the live synth only";

pub type Reply = McpReply<RenderSnapshot>;

/// What of the app an operation may read or change.
pub struct McpContext<'a> {
    pub program: &'a mut Program,
    pub library: LibraryTools<'a, TalosPatches>,
    /// The engine and the hardware.
    pub control: &'a Control,
    /// The app's volume.
    pub master_volume: &'a mut f32,
    pub muted: bool,
    /// 0 while the audio device has not reported one.
    pub sample_rate: u32,
    /// Working copies that the live synth does not hear.
    pub buffers: &'a mut Buffers<Program>,
}

pub fn answer(ctx: &mut McpContext<'_>, op: McpOp) -> Result<Reply, String> {
    if op.layer().is_some_and(|layer| !is_the_kit(layer)) {
        return Err(NO_LAYERS.to_owned());
    }
    let json = match op {
        McpOp::Transport { command, .. } => {
            let running = command == TransportCommand::Start;
            ctx.control.engine.run_sequencer(running);
            json!({ "running": running })
        }
        McpOp::GetPatch { groups, .. } => {
            let mut summary = summary(ctx);
            describe_kit(&mut summary, &ctx.program.kit, groups.as_deref())?;
            summary
        }
        McpOp::InitPatch { .. } => {
            play(ctx, Program::default());
            summary(ctx)
        }
        McpOp::GetModulation { .. }
        | McpOp::SetParams { .. }
        | McpOp::SetModulation { .. }
        | McpOp::ClearModulation { .. }
        | McpOp::SetArpeggiator { .. }
        | McpOp::GetSequence { .. }
        | McpOp::SetSequence { .. }
        | McpOp::SetGatedSequence { .. }
        | McpOp::ClearSequence { .. } => {
            let mut program = ctx.program.clone();
            let reply = edit(&mut program, op)?;
            play_changes(ctx, program);
            reply
        }
        McpOp::SetLayerSetup(setup) => set_volume(ctx, &setup)?,
        McpOp::ListPatches {
            filter,
            folder,
            recursive,
        } => ctx
            .library
            .list(filter.as_deref(), folder.as_deref(), recursive)?,
        McpOp::LoadPatch { name } => {
            let (path, program) = ctx.library.read(&name)?;
            play(ctx, program);
            ctx.library.store.set_loaded_patch(&path, ctx.program);
            summary(ctx)
        }
        McpOp::NewPatch {
            name,
            from_current,
            tone_only,
        } => {
            let path = ctx.library.save_target(&name, false)?;
            let program = match (from_current, tone_only) {
                (false, _) => Program::default(),
                (true, true) => tone_of(ctx.program.clone()),
                (true, false) => ctx.program.clone(),
            };
            if program != *ctx.program {
                play(ctx, program);
            }
            ctx.library.save(&path, ctx.program)?;
            summary(ctx)
        }
        McpOp::SavePatch { name, overwrite } => {
            let name = name.unwrap_or_else(|| ctx.library.store.loaded_name().to_owned());
            if name.trim().is_empty() {
                return Err("The current patch has no name yet; pass a name to save it".into());
            }
            let path = ctx.library.save_target(&name, overwrite)?;
            ctx.library.save(&path, ctx.program)?;
            summary(ctx)
        }
        McpOp::CreateFolder { path } => ctx.library.create_folder(&path)?,
        McpOp::MovePatch { from, to } => ctx.library.move_item(&from, &to)?,
        McpOp::DeletePatch { name } => ctx.library.delete(&name)?,
        McpOp::NoteOn { note, velocity } => {
            ctx.control.note_on(note, velocity);
            json!({ "note_on": note, "name": note_name(note) })
        }
        McpOp::NoteOff { note } => {
            ctx.control.note_off(note);
            json!({ "note_off": note })
        }
        McpOp::AllNotesOff => {
            ctx.control.stop_all();
            json!({ "all_notes_off": true })
        }
        McpOp::Snapshot { source } => {
            return snapshot(ctx, source).map(|snapshot| McpReply::Snapshot(Box::new(snapshot)));
        }
        McpOp::NewBuffer { from, tone_only } => new_buffer(ctx, from, tone_only)?,
        McpOp::ApplyBuffer { buffer, .. } => {
            let taken = ctx.buffers.take(&buffer)?;
            let program = taken.sound.clone();
            ctx.buffers.put(&buffer, taken);
            let mut summary = apply_program(ctx, program);
            summary["applied_buffer"] = json!(buffer);
            summary
        }
        McpOp::InBuffer { buffer: id, op } => {
            let mut buffer = ctx.buffers.take(&id)?;
            let reply = in_buffer(ctx, &mut buffer, *op);
            ctx.buffers.put(&id, buffer);
            let mut reply = reply?;
            reply["buffer"] = json!(id);
            reply
        }
    };
    Ok(McpReply::Json(json))
}

/// Whether `name` is what other synths call their only layer.
fn is_the_kit(name: &str) -> bool {
    matches!(normalize(name).as_str(), "1" | "a" | "layer1" | "layera")
}

/// Makes `program` the live one, unsaved, under whatever name was loaded before.
pub fn apply_program(ctx: &mut McpContext<'_>, program: Program) -> Value {
    play(ctx, program);
    summary(ctx)
}

fn play(ctx: &mut McpContext<'_>, program: Program) {
    ctx.control.play_program(&program);
    *ctx.program = program;
}

/// Makes `program`, which came of the live one, the live one. A pattern plays on.
fn play_changes(ctx: &mut McpContext<'_>, program: Program) {
    let (old, new) = (&*ctx.program, &program);
    if !ctx
        .control
        .engine
        .change_patterns(&old.patterns, &new.patterns)
    {
        play(ctx, program);
        return;
    }
    let changed: Vec<ParamId> = ParamId::all()
        .filter(|id| new.kit.param(*id) != old.kit.param(*id))
        .collect();
    // Alone, another model would set its own knobs, also those that stay as they were.
    let is_model = |id: &ParamId| matches!(id, ParamId::Voice(_, VoiceParam::Model));
    if changed.len() >= BULK_EDIT_THRESHOLD || changed.iter().any(is_model) {
        ctx.control.play_kit(&new.kit);
    } else {
        for id in changed {
            ctx.control.set_param(id, new.kit.param(id));
        }
    }
    *ctx.program = program;
}

/// Does `op` to the program of a buffer, or saves it.
fn in_buffer(
    ctx: &mut McpContext<'_>,
    buffer: &mut Buffer<Program>,
    op: McpOp,
) -> Result<Value, String> {
    match op {
        McpOp::GetPatch { groups, .. } => {
            let mut reply = json!({ "name": buffer.name });
            describe_kit(&mut reply, &buffer.sound.kit, groups.as_deref())?;
            Ok(reply)
        }
        McpOp::InitPatch { .. } => {
            buffer.sound = Program::default();
            Ok(json!({ "name": buffer.name }))
        }
        McpOp::SetLayerSetup(_) => Err(ONLY_THE_VOLUME.to_owned()),
        McpOp::SavePatch { name, overwrite } => {
            let name = name
                .filter(|name| !name.trim().is_empty())
                .ok_or("Give a name to save the buffer under")?;
            let path = ctx.library.save_target(&name, overwrite)?;
            buffer.name = ctx.library.write(&path, &buffer.sound)?.to_string();
            Ok(json!({
                "saved": buffer.name,
                "note": "The live synth was not changed; apply_buffer to hear it.",
            }))
        }
        op => {
            // If something in it is wrong, nothing changes.
            let mut edited = buffer.sound.clone();
            let reply = edit(&mut edited, op)?;
            buffer.sound = edited;
            Ok(reply)
        }
    }
}

/// Reads or changes `program`, which is of no use after an error.
fn edit(program: &mut Program, op: McpOp) -> Result<Value, String> {
    match op {
        McpOp::GetSequence { .. } => {}
        McpOp::SetSequence {
            steps,
            bpm,
            clock_divide,
            ..
        } => {
            if let Some(bpm) = bpm {
                let params = Map::from_iter([("bpm".to_owned(), json!(bpm))]);
                set_params(&mut program.kit, &params)?;
            }
            sequence::set_hits(program, &steps, clock_divide.as_deref())?;
        }
        McpOp::SetGatedSequence { mode, tracks, .. } => {
            sequence::set_tracks(program, mode.as_deref(), &tracks)?;
        }
        McpOp::ClearSequence { sequencer, .. } => sequence::clear(program, &sequencer)?,
        McpOp::SetParams { params, .. } => return set_params(&mut program.kit, &params),
        McpOp::GetModulation { .. }
        | McpOp::SetModulation { .. }
        | McpOp::ClearModulation { .. } => return Err(NO_MODULATION.to_owned()),
        McpOp::SetArpeggiator { .. } => return Err(NO_ARPEGGIATOR.to_owned()),
        _ => return Err(NOT_IN_A_BUFFER.to_owned()),
    }
    Ok(sequence::describe(program))
}

fn set_params(kit: &mut Kit, params: &Map<String, Value>) -> Result<Value, String> {
    let mut parsed = parse_params(&PARAMS, params)?;
    // A model sets its own knobs, so it goes before what is given for them.
    parsed.sort_by_key(|value| value.spec.index.0);
    let mut applied = Map::new();
    let mut clamped = Vec::new();
    for value in parsed {
        let id = param_id(value.spec);
        kit.set_param(id, value.value);
        applied.insert(
            value.spec.key.into(),
            display_value(value.spec, kit.param(id)),
        );
        if value.clamped {
            clamped.push(value.spec.key);
        }
    }
    let mut reply = json!({ "applied": applied });
    if !clamped.is_empty() {
        reply["clamped"] = json!(clamped);
    }
    Ok(reply)
}

fn set_volume(ctx: &mut McpContext<'_>, setup: &LayerSetupInput) -> Result<Value, String> {
    let LayerSetupInput {
        mode: None,
        split_point: None,
        edit_layer: None,
        filter_model: None,
        master_volume: Some(volume),
        layers: None | Some(1),
        zones,
    } = setup
    else {
        return Err(ONLY_THE_VOLUME.to_owned());
    };
    if !zones.is_empty() {
        return Err(ONLY_THE_VOLUME.to_owned());
    }
    *ctx.master_volume = volume.clamp(0.0, 1.0);
    if !ctx.muted {
        ctx.control.set_master_volume(*ctx.master_volume);
    }
    Ok(summary(ctx))
}

fn new_buffer(
    ctx: &mut McpContext<'_>,
    from: BufferFrom,
    tone_only: bool,
) -> Result<Value, String> {
    let (mut program, name) = match from {
        BufferFrom::Current => (ctx.program.clone(), current_name(ctx)),
        BufferFrom::Init => (Program::default(), "init".to_owned()),
        BufferFrom::Named(name) => {
            let (path, program) = ctx.library.read(&name)?;
            (program, path)
        }
    };
    if tone_only {
        program = tone_of(program);
    }
    let id = ctx.buffers.create(Buffer::new(program, name.clone()));
    Ok(json!({
        "buffer": id,
        "from": name,
        "scope": if tone_only { "tone" } else { "program" },
        "note": "Edit it with the buffer argument of the editing tools, render_preview and compare it with source set to this id, and apply_buffer when it is ready. The live synth does not change until then.",
    }))
}

/// The kit without its patterns.
fn tone_of(program: Program) -> Program {
    Program::from(program.kit)
}

fn snapshot(ctx: &mut McpContext<'_>, source: PatchSource) -> Result<RenderSnapshot, String> {
    let (program, name) = match source {
        PatchSource::Current => (ctx.program.clone(), current_name(ctx)),
        PatchSource::Named(name) => match ctx.buffers.peek(name.trim()) {
            Some(buffer) => (buffer.sound, format!("{} ({})", buffer.name, name.trim())),
            None => {
                let (path, program) = ctx.library.read(&name)?;
                (program, path)
            }
        },
    };
    Ok(RenderSnapshot {
        program,
        name,
        sample_rate: if ctx.sample_rate > 0 {
            ctx.sample_rate
        } else {
            FALLBACK_SAMPLE_RATE
        },
    })
}

/// Name and save state of the live patch.
fn summary(ctx: &McpContext<'_>) -> Value {
    json!({
        "name": current_name(ctx),
        "modified": ctx.library.store.is_modified(ctx.program),
        "master_volume": round_sig(*ctx.master_volume),
    })
}

fn current_name(ctx: &McpContext<'_>) -> String {
    ctx.library.store.loaded_name().trim().to_owned()
}

/// Adds the parameters of these groups to `reply`, or all of them.
fn describe_kit(reply: &mut Value, kit: &Kit, groups: Option<&[String]>) -> Result<(), String> {
    let groups = groups
        .map(|groups| parse_groups(&PARAMS, groups))
        .transpose()?;
    reply["params"] = Value::Object(values(kit, groups.as_deref()));
    Ok(())
}

/// The values of `kit` by key.
pub(super) fn values(kit: &Kit, groups: Option<&[&'static str]>) -> Map<String, Value> {
    ParamId::all()
        .map(|id| (id.spec(), kit.param(id)))
        .filter(|(spec, _)| groups.is_none_or(|groups| groups.contains(&spec.group)))
        .map(|(spec, value)| (spec.key.to_owned(), display_value(spec, value)))
        .collect()
}

fn param_id(spec: &ParamSpec) -> ParamId {
    ParamId::from_index(spec.index).expect("a spec of Talos's own table")
}
