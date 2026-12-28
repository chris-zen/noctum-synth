//! Answers the tools of the app's MCP server on the UI thread.
//!
//! What an operation names is checked before anything changes, and an error says what
//! would have been right. What Chimera lacks it refuses, with what to do instead.
//!
//! An edit is made to a copy of a patch, the live one or that of a buffer. What it
//! changed goes to the engine if it was the live one, as if knobs had been turned.

use serde_json::{Map, Value, json};

use synth_chimera::{
    MOD_SLOTS, ModDestination, ModSlot, ModSource, PARAMS, ParamId, Patch, Program,
};
use synth_core::param::ParamSpec;
use synth_desktop_core::mcp::{
    BULK_EDIT_THRESHOLD, FALLBACK_SAMPLE_RATE,
    buffers::{Buffer, Buffers},
    library::LibraryTools,
    notes::note_name,
    op::{
        ArpeggiatorInput, BufferFrom, LayerSetupInput, McpOp, McpReply, PatchSource,
        TransportCommand,
    },
    params::{display_value, normalize, parse_groups, parse_params},
    round_sig,
};

use crate::{
    mcp::{render::RenderSnapshot, sequence},
    output::Control,
    patch_format::ChimeraPatches,
};

const NO_LAYERS: &str = "Chimera has no layers: one patch is the whole sound. Leave out layer, \
    mode, split_point and edit_layer.";
const NO_FILTER_MODELS: &str = "Chimera has no filter models. Its filter is a resonator: with \
    set_params, set resonator_engine to Filter, and see filter_mode and filter_drive.";
const NOT_IN_A_BUFFER: &str = "That tool works on the live synth only";

pub type Reply = McpReply<RenderSnapshot>;

/// What of the app an operation may read or change.
pub struct McpContext<'a> {
    pub program: &'a mut Program,
    pub library: LibraryTools<'a, ChimeraPatches>,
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
    if op.layer().is_some() {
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
            describe_patch(&mut summary, ctx.program, groups.as_deref())?;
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
        McpOp::SetLayerSetup(setup) => set_layer_setup(ctx, &setup)?,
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
    let engine = &ctx.control.engine;
    if !engine.change_patterns(&ctx.program.patterns, &program.patterns) {
        return play(ctx, program);
    }
    let changed: Vec<ParamId> = ParamId::ALL
        .into_iter()
        .filter(|id| program.param(*id) != ctx.program.param(*id))
        .collect();
    if changed.len() >= BULK_EDIT_THRESHOLD {
        ctx.control.play_patch(&program);
    } else {
        for id in changed {
            ctx.control.set_param(id, program.param(id));
        }
    }
    *ctx.program = program;
}

/// Does `op` to the sound of a buffer, or saves it.
fn in_buffer(
    ctx: &mut McpContext<'_>,
    buffer: &mut Buffer<Program>,
    op: McpOp,
) -> Result<Value, String> {
    match op {
        McpOp::GetPatch { groups, .. } => {
            let mut reply = json!({ "name": buffer.name });
            describe_patch(&mut reply, &buffer.sound, groups.as_deref())?;
            Ok(reply)
        }
        McpOp::InitPatch { .. } => {
            buffer.sound = Program::default();
            Ok(json!({ "name": buffer.name }))
        }
        McpOp::GetModulation { .. }
        | McpOp::SetParams { .. }
        | McpOp::SetModulation { .. }
        | McpOp::ClearModulation { .. }
        | McpOp::SetArpeggiator { .. }
        | McpOp::GetSequence { .. }
        | McpOp::SetSequence { .. }
        | McpOp::SetGatedSequence { .. }
        | McpOp::ClearSequence { .. } => edit_copy(&mut buffer.sound, op),
        McpOp::SetLayerSetup(setup) => {
            check_layer_setup(&setup)?;
            Err("master_volume is the app's and not in a buffer; leave out buffer to set it".into())
        }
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
        _ => Err(NOT_IN_A_BUFFER.to_owned()),
    }
}

/// As [`edit`], but if something in `op` is wrong, nothing changes.
fn edit_copy(program: &mut Program, op: McpOp) -> Result<Value, String> {
    let mut edited = program.clone();
    let reply = edit(&mut edited, op)?;
    *program = edited;
    Ok(reply)
}

/// Reads or changes `program`, which is of no use after an error.
fn edit(program: &mut Program, op: McpOp) -> Result<Value, String> {
    let patch = &mut program.patch;
    match op {
        McpOp::GetSequence { .. } => Ok(sequence::describe(program)),
        McpOp::SetSequence {
            steps,
            bpm,
            clock_divide,
            ..
        } => {
            let clock = arpeggiator_params(ArpeggiatorInput {
                bpm,
                clock_divide,
                ..ArpeggiatorInput::default()
            });
            if !clock.is_empty() {
                set_params(patch, &clock)?;
            }
            sequence::set_notes(program, &steps)?;
            Ok(sequence::describe(program))
        }
        McpOp::SetGatedSequence { mode, tracks, .. } => {
            sequence::set_tracks(program, mode.as_deref(), &tracks)?;
            Ok(sequence::describe(program))
        }
        McpOp::ClearSequence { sequencer, .. } => {
            sequence::clear(program, &sequencer)?;
            Ok(sequence::describe(program))
        }
        McpOp::GetModulation { .. } => Ok(json!({ "routes": routes(patch) })),
        McpOp::SetParams { params, .. } => set_params(patch, &params),
        McpOp::SetModulation {
            slot,
            source,
            destination,
            amount,
            ..
        } => {
            let route = ModSlot {
                enabled: true,
                source: parse_source(source.as_deref())?,
                destination: parse_destination(&destination)?,
                amount: amount.clamp(-1.0, 1.0),
            };
            set_route(patch, parse_slot(&slot)?, route)
        }
        McpOp::ClearModulation { slot, .. } => {
            set_route(patch, parse_slot(&slot)?, ModSlot::default())
        }
        McpOp::SetArpeggiator { arpeggiator, .. } => {
            let params = arpeggiator_params(arpeggiator);
            if params.is_empty() {
                return Err("Nothing to change".to_owned());
            }
            set_params(patch, &params)
        }
        _ => Err(NOT_IN_A_BUFFER.to_owned()),
    }
}

fn set_params(patch: &mut Patch, params: &Map<String, Value>) -> Result<Value, String> {
    let parsed = parse_params(&PARAMS, params)?;
    let mut applied = Map::new();
    let mut clamped = Vec::new();
    for value in parsed {
        let id = param_id(value.spec);
        patch.set_param(id, value.value);
        applied.insert(
            value.spec.key.into(),
            display_value(value.spec, patch.param(id)),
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

fn set_route(patch: &mut Patch, slot: usize, route: ModSlot) -> Result<Value, String> {
    patch.modulation[slot] = route;
    Ok(json!({
        "slot": slot + 1,
        "enabled": route.enabled && route.source != ModSource::Off,
        "routes": routes(patch),
    }))
}

fn arpeggiator_params(input: ArpeggiatorInput) -> Map<String, Value> {
    [
        (ParamId::ArpEnabled, input.enabled.map(Value::from)),
        (ParamId::ArpMode, input.mode.map(Value::from)),
        // Choices are counted from 0.
        (
            ParamId::ArpRange,
            input.octaves.map(|octaves| json!(f32::from(octaves) - 1.0)),
        ),
        (
            ParamId::ArpRepeats,
            input.repeats.map(|repeats| json!(f32::from(repeats) - 1.0)),
        ),
        (ParamId::ArpHold, input.hold.map(Value::from)),
        (ParamId::Bpm, input.bpm.map(Value::from)),
        (ParamId::ClockDivide, input.clock_divide.map(Value::from)),
    ]
    .into_iter()
    .filter_map(|(id, value)| Some((id.spec().key.to_owned(), value?)))
    .collect()
}

fn set_layer_setup(ctx: &mut McpContext<'_>, setup: &LayerSetupInput) -> Result<Value, String> {
    check_layer_setup(setup)?;
    if let Some(volume) = setup.master_volume {
        *ctx.master_volume = volume.clamp(0.0, 1.0);
        if !ctx.muted {
            ctx.control.set_master_volume(*ctx.master_volume);
        }
    }
    Ok(summary(ctx))
}

/// Of the setup Chimera has only the volume.
fn check_layer_setup(setup: &LayerSetupInput) -> Result<(), String> {
    if setup.filter_model.is_some() {
        return Err(NO_FILTER_MODELS.to_owned());
    }
    if setup.mode.is_some() || setup.split_point.is_some() || setup.edit_layer.is_some() {
        return Err(format!("{NO_LAYERS} master_volume can be set."));
    }
    Ok(())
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

/// The sound without its arpeggio and its patterns.
fn tone_of(mut program: Program) -> Program {
    program.arp.enabled = false;
    program.patterns = Default::default();
    program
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

/// Adds the parameters of these groups to `reply`, or all of them with the routes.
fn describe_patch(
    reply: &mut Value,
    patch: &Patch,
    groups: Option<&[String]>,
) -> Result<(), String> {
    let groups = groups
        .map(|groups| parse_groups(&PARAMS, groups))
        .transpose()?;
    reply["params"] = Value::Object(values(patch, groups.as_deref()));
    if groups.is_none() {
        reply["modulation"] = json!(routes(patch));
    }
    Ok(())
}

/// The values of `patch` by key.
pub(super) fn values(patch: &Patch, groups: Option<&[&'static str]>) -> Map<String, Value> {
    ParamId::ALL
        .into_iter()
        .map(|id| (id.spec(), patch.param(id)))
        .filter(|(spec, _)| {
            !spec.hidden && groups.is_none_or(|groups| groups.contains(&spec.group))
        })
        .map(|(spec, value)| (spec.key.to_owned(), display_value(spec, value)))
        .collect()
}

/// The routes that have a source.
fn routes(patch: &Patch) -> Vec<Value> {
    let slots = patch.modulation.iter().enumerate();
    slots
        .filter(|(_, route)| route.source != ModSource::Off)
        .map(|(index, route)| {
            json!({
                "slot": index + 1,
                "enabled": route.enabled,
                "source": route.source.name(),
                "destination": route.destination.name(),
                "amount": round_sig(route.amount),
            })
        })
        .collect()
}

/// Slots are 1-8. Other synths have some with a fixed source, named after it.
fn parse_slot(slot: &Value) -> Result<usize, String> {
    let number = match slot {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => {
            let text = normalize(text);
            text.strip_prefix("mod").unwrap_or(&text).parse().ok()
        }
        _ => None,
    };
    number
        .and_then(|number| usize::try_from(number).ok()?.checked_sub(1))
        .filter(|slot| *slot < MOD_SLOTS)
        .ok_or_else(|| {
            format!(
                "slot must be 1-{MOD_SLOTS}, got {slot}. Chimera has no slots with a fixed \
                 source: take a free one and name its source, {}",
                names(ModSource::ALL.map(ModSource::name).iter())
            )
        })
}

fn parse_source(source: Option<&str>) -> Result<ModSource, String> {
    let options = names(ModSource::ALL.map(ModSource::name).iter());
    let Some(name) = source else {
        return Err(format!("source is missing; options are {options}"));
    };
    let mut all = ModSource::ALL.into_iter();
    all.find(|source| normalize(source.name()) == normalize(name))
        .ok_or_else(|| format!("Unknown modulation source {name:?}; options are {options}"))
}

fn parse_destination(name: &str) -> Result<ModDestination, String> {
    let mut all = ModDestination::ALL.into_iter();
    all.find(|destination| normalize(destination.name()) == normalize(name))
        .ok_or_else(|| {
            format!(
                "Unknown modulation destination {name:?}; options are {}. clear_modulation turns \
                 a slot off",
                names(ModDestination::ALL.map(ModDestination::name).iter())
            )
        })
}

fn names<'a>(names: impl Iterator<Item = &'a &'static str>) -> String {
    names.copied().collect::<Vec<_>>().join(", ")
}

fn param_id(spec: &ParamSpec) -> ParamId {
    ParamId::from_index(spec.index).expect("a spec of Chimera's own table")
}
