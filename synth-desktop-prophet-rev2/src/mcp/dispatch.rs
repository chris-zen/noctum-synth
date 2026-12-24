//! Applies MCP operations on the UI thread.
//!
//! Every edit goes through the same patch and engine calls the knobs use, so the
//! editor, the audio engine, the MIDI-out echo, and the "modified" marker stay in
//! step whether a change came from the mouse or from an AI client.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use synth_core::dsp::{FilterOversampling, FilterType};
use synth_prophet::rev2::{
    LayerId, LayerMode, LayerPatch, LayerTarget, ModDestination, ModRoute, ModSource, Patch,
    PatchName, ReverbAlgorithm, SequenceClear,
};

use synth_desktop_core::{
    library::{
        ItemKind, LibraryPath, ResolveError, Snapshot,
        ui::{Change, Item},
    },
    mcp::notes::note_name,
};

use crate::{
    engine::SynthEngineControl,
    mcp::{
        bridge::{
            BufferFrom, LayerChoice, LayerSetup, McpOp, McpReply, PatchSource, RenderSnapshot,
            TransportCommand,
        },
        buffers::{Buffer, Buffers},
        params::{display_value, layer_params, modulation_routes, route_name},
        sequence::{SequenceEdit, sequence_json, sequence_updates},
    },
    patch_store::PatchManager,
    render_threads::RenderThreads,
    ui::params::ParamsState,
};

/// Edits of at least this many parameters reload the whole program at once
/// instead of queueing one engine message each.
const BULK_EDIT_THRESHOLD: usize = 24;
/// Most patch names one `list_patches` reply carries.
const PATCH_LIST_LIMIT: usize = 200;
/// Sample rate offline renders use when the audio device has not reported one.
const FALLBACK_SAMPLE_RATE: u32 = 48_000;

/// App state an operation may read or change.
pub struct McpContext<'a> {
    pub patch: &'a mut Patch,
    pub edit_layer: &'a mut LayerId,
    pub patch_mgr: &'a mut PatchManager,
    pub engine: &'a SynthEngineControl,
    pub params_state: &'a mut ParamsState,
    pub filter_type: &'a mut FilterType,
    pub muted: bool,
    pub filter_oversampling: FilterOversampling,
    pub reverb_algorithm: ReverbAlgorithm,
    pub sample_rate: u32,
    /// Threads offline renders use.
    pub render_threads: RenderThreads,
    pub allow_overwrite: bool,
    /// Patch files written over MCP this session; they may be saved again freely.
    pub created_patches: &'a mut BTreeSet<String>,
    /// Working copies the AI edits without the live synth hearing them.
    pub buffers: &'a mut Buffers,
    /// What was moved or trashed, for the app to follow.
    pub changes: &'a mut Vec<Change>,
    /// False while a buffer is edited: nothing is sent to the audio engine.
    pub live: bool,
}

impl McpContext<'_> {
    /// The audio engine, unless the operation is on a buffer.
    fn engine(&self) -> Option<&SynthEngineControl> {
        self.live.then_some(self.engine)
    }
}

/// Runs `op` against the live app state.
pub fn handle(ctx: &mut McpContext<'_>, op: McpOp) -> Result<McpReply, String> {
    let json = match op {
        McpOp::GetPatch { layer, groups } => get_patch(ctx, layer, groups.as_deref()),
        McpOp::SetParams { layer, values } => set_params(ctx, layer, &values),
        McpOp::SetLayerSetup(setup) => set_layer_setup(ctx, &setup)?,
        McpOp::InitPatch { layer } => init_patch(ctx, layer),
        McpOp::ListPatches {
            filter,
            folder,
            recursive,
        } => list_patches(ctx, filter.as_deref(), folder.as_deref(), recursive)?,
        McpOp::LoadPatch { name } => load_patch(ctx, &name)?,
        McpOp::ApplyPatch {
            patch,
            edit_layer,
            filter_type,
        } => apply_patch(ctx, *patch, edit_layer, filter_type),
        McpOp::NewPatch {
            name,
            from_current,
            tone_only,
        } => new_patch(ctx, &name, from_current, tone_only)?,
        McpOp::SavePatch { name, overwrite } => save_patch(ctx, name.as_deref(), overwrite)?,
        McpOp::CreateFolder { path } => create_folder(ctx, &path)?,
        McpOp::MovePatch { from, to } => move_patch(ctx, &from, &to)?,
        McpOp::DeletePatch { name } => delete_patch(ctx, &name)?,
        McpOp::SetModulation {
            layer,
            route,
            source,
            destination,
            amount,
        } => set_modulation(ctx, layer, route, source, destination, amount),
        McpOp::GetSequence { layer } => get_sequence(ctx, layer),
        McpOp::EditSequence { layer, edit } => edit_sequence(ctx, layer, &edit),
        McpOp::Transport { layer, command } => transport(ctx, layer, command),
        McpOp::NoteOn { note, velocity } => {
            ctx.engine.note_on(note, velocity);
            json!({ "note_on": note, "name": note_name(note) })
        }
        McpOp::NoteOff { note } => {
            ctx.engine.note_off(note);
            json!({ "note_off": note })
        }
        McpOp::AllNotesOff => {
            ctx.engine.all_notes_off();
            json!({ "all_notes_off": true })
        }
        McpOp::Snapshot { source } => {
            return snapshot(ctx, source).map(|snapshot| McpReply::Snapshot(Box::new(snapshot)));
        }
        McpOp::NewBuffer { from, tone_only } => new_buffer(ctx, from, tone_only)?,
        McpOp::ApplyBuffer { buffer, .. } => apply_buffer(ctx, &buffer)?,
        McpOp::InBuffer { buffer, op } => in_buffer(ctx, &buffer, *op)?,
    };
    Ok(McpReply::Json(json))
}

fn get_patch(
    ctx: &McpContext<'_>,
    layer: Option<LayerChoice>,
    groups: Option<&[&'static str]>,
) -> Value {
    let layers = match layer {
        Some(choice) => vec![choice.resolve(*ctx.edit_layer)],
        None => audible_layers(ctx.patch.mode, *ctx.edit_layer),
    };
    let mut details = Map::new();
    for id in layers {
        let layer = ctx.patch.layer(id);
        let mut entry = Map::new();
        entry.insert("name".into(), json!(layer.name.as_str()));
        entry.insert("params".into(), Value::Object(layer_params(layer, groups)));
        if groups.is_none() {
            entry.insert("modulation".into(), json!(modulation_routes(layer)));
        }
        details.insert(layer_label(id).into(), Value::Object(entry));
    }
    let mut summary = patch_summary(ctx);
    summary["layers"] = Value::Object(details);
    summary
}

fn set_params(
    ctx: &mut McpContext<'_>,
    layer: LayerChoice,
    values: &[(synth_prophet::rev2::ParamId, f32)],
) -> Value {
    let layer = layer.resolve(*ctx.edit_layer);
    let bulk = values.len() >= BULK_EDIT_THRESHOLD;
    for &(param, value) in values {
        ctx.patch.layer_mut(layer).set_param(param, value);
        if !bulk && let Some(engine) = ctx.engine() {
            engine.set_layer_param(layer, param, value);
        }
    }
    if bulk && let Some(engine) = ctx.engine() {
        engine.reload_program_preserving_edit(ctx.patch, *ctx.edit_layer, ctx.muted);
    }
    let mut applied = Map::new();
    ctx.patch.layer(layer).for_each_param(|param, value| {
        if values.iter().any(|(changed, _)| *changed == param) {
            let spec = param.spec();
            applied.insert(spec.key.into(), display_value(spec, value));
        }
    });
    json!({ "layer": layer_label(layer), "applied": applied })
}

fn set_layer_setup(ctx: &mut McpContext<'_>, setup: &LayerSetup) -> Result<Value, String> {
    if let Some(filter_type) = setup.filter_type {
        if !filter_type.is_implemented() {
            return Err(format!(
                "Filter model {} is not available",
                filter_type.name()
            ));
        }
        *ctx.filter_type = filter_type;
        if let Some(engine) = ctx.engine() {
            engine.set_filter_type(filter_type);
        }
    }
    if let Some(mode) = setup.mode {
        ctx.patch.mode = mode;
        if let Some(engine) = ctx.engine() {
            engine.set_layer_mode(mode);
        }
    }
    if let Some(split_point) = setup.split_point {
        ctx.patch.set_split_point(split_point);
        if let Some(engine) = ctx.engine() {
            engine.set_split_point(ctx.patch.split_point);
        }
    }
    if let Some(layer) = setup.edit_layer {
        *ctx.edit_layer = layer;
        if let Some(engine) = ctx.engine() {
            engine.set_edit_layer(layer);
        }
    }
    if let Some(volume) = setup.master_volume {
        ctx.params_state.master_volume = volume.clamp(0.0, 1.0);
        if !ctx.muted
            && let Some(engine) = ctx.engine()
        {
            engine.set_master_volume(ctx.params_state.master_volume);
        }
    }
    Ok(patch_summary(ctx))
}

fn init_patch(ctx: &mut McpContext<'_>, layer: Option<LayerChoice>) -> Value {
    match layer {
        None => {
            *ctx.patch = Patch::default();
            *ctx.edit_layer = LayerId::A;
            if let Some(engine) = ctx.engine() {
                engine.load_program_respecting_mute(ctx.patch, ctx.muted);
            }
        }
        Some(choice) => {
            let layer = choice.resolve(*ctx.edit_layer);
            let name = ctx.patch.layer(layer).name.clone();
            *ctx.patch.layer_mut(layer) = LayerPatch {
                name,
                ..LayerPatch::default()
            };
            if let Some(engine) = ctx.engine() {
                engine.reload_program_preserving_edit(ctx.patch, *ctx.edit_layer, ctx.muted);
            }
        }
    }
    patch_summary(ctx)
}

fn list_patches(
    ctx: &mut McpContext<'_>,
    filter: Option<&str>,
    folder: Option<&str>,
    recursive: bool,
) -> Result<Value, String> {
    ctx.patch_mgr.refresh();
    let needle = filter.map(str::to_ascii_lowercase).unwrap_or_default();
    let snapshot = ctx.patch_mgr.snapshot();
    let folder = match folder {
        Some(name) => find_folder(&snapshot, name)?,
        None => LibraryPath::root(),
    };
    let listed = |parent: LibraryPath| {
        if recursive {
            parent.is_within(&folder)
        } else {
            parent == folder
        }
    };
    let matching: Vec<&LibraryPath> = snapshot
        .patches()
        .iter()
        .filter(|path| listed(path.parent()))
        .filter(|path| path.as_str().to_ascii_lowercase().contains(&needle))
        .collect();
    let folders: Vec<Value> = snapshot
        .folders()
        .iter()
        .filter(|path| !path.is_root() && listed(path.parent()))
        .map(|path| json!({ "path": path, "patches": snapshot.patch_count(path) }))
        .collect();
    let user = matching.iter().filter(|path| !path.is_factory()).count();
    Ok(json!({
        "folders": folders,
        "total": matching.len(),
        "user_patches": user,
        "factory_patches": matching.len() - user,
        "truncated": matching.len() > PATCH_LIST_LIMIT,
        "names": matching.into_iter().take(PATCH_LIST_LIMIT).collect::<Vec<_>>(),
        "loaded": ctx.patch_mgr.loaded_name,
    }))
}

fn load_patch(ctx: &mut McpContext<'_>, name: &str) -> Result<Value, String> {
    ctx.patch_mgr.refresh();
    let file_name = resolve_patch_name(ctx.patch_mgr, name)?;
    let loaded = ctx
        .patch_mgr
        .load_patch(&file_name)
        .ok_or_else(|| format!("Patch {file_name:?} could not be read"))?;
    *ctx.patch = loaded;
    *ctx.edit_layer = LayerId::A;
    ctx.engine
        .load_program_respecting_mute(ctx.patch, ctx.muted);
    ctx.patch_mgr.set_loaded_patch(&file_name, ctx.patch);
    Ok(patch_summary(ctx))
}

/// The patch stays unsaved, under whatever name was loaded before.
fn apply_patch(
    ctx: &mut McpContext<'_>,
    patch: Patch,
    edit_layer: LayerId,
    filter_type: FilterType,
) -> Value {
    *ctx.patch = patch;
    *ctx.edit_layer = edit_layer;
    *ctx.filter_type = filter_type;
    ctx.engine.set_filter_type(filter_type);
    ctx.engine
        .reload_program_preserving_edit(ctx.patch, edit_layer, ctx.muted);
    patch_summary(ctx)
}

fn new_patch(
    ctx: &mut McpContext<'_>,
    name: &str,
    from_current: bool,
    tone_only: bool,
) -> Result<Value, String> {
    let target = save_target(ctx, name, false)?;
    if !from_current {
        *ctx.patch = Patch::default();
        *ctx.edit_layer = LayerId::A;
        ctx.engine
            .load_program_respecting_mute(ctx.patch, ctx.muted);
    } else if tone_only {
        strip_to_tone(ctx.patch);
        ctx.engine
            .reload_program_preserving_edit(ctx.patch, *ctx.edit_layer, ctx.muted);
    }
    write_named_patch(ctx, &target)?;
    Ok(patch_summary(ctx))
}

fn save_patch(
    ctx: &mut McpContext<'_>,
    name: Option<&str>,
    overwrite: bool,
) -> Result<Value, String> {
    let name = match name {
        Some(name) => name.to_owned(),
        None => ctx.patch_mgr.loaded_name.clone(),
    };
    if name.trim().is_empty() {
        return Err("The current patch has no name yet; pass a name to save it".into());
    }
    let target = save_target(ctx, &name, overwrite)?;
    write_named_patch(ctx, &target)?;
    Ok(patch_summary(ctx))
}

/// Where a save goes and what the program's layer A is called.
struct SaveTarget {
    path: LibraryPath,
    display_name: PatchName,
}

fn save_target(
    ctx: &mut McpContext<'_>,
    name: &str,
    overwrite: bool,
) -> Result<SaveTarget, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Patch name must not be empty".into());
    }
    ctx.patch_mgr.refresh();
    let path = named_path(ctx.patch_mgr, trimmed)?;
    if path.is_factory() {
        return Err(format!(
            "\"{path}\" is factory content, which is read-only; choose a name such as U01-Name"
        ));
    }
    let existing = ctx.patch_mgr.existing(&path).cloned();
    if let Some(found) = &existing
        && !ctx.created_patches.contains(found.as_str())
    {
        if !overwrite {
            return Err(format!(
                "A patch named \"{found}\" already exists; pass overwrite: true to replace it, or pick another name"
            ));
        }
        if !ctx.allow_overwrite {
            return Err(format!(
                "Replacing the existing patch \"{found}\" needs \"Allow the AI to overwrite existing patches\" in the app's Settings > MCP server; ask the user, or save under another name"
            ));
        }
    }
    Ok(SaveTarget {
        display_name: display_name(trimmed.rsplit('/').next().unwrap_or(trimmed)),
        path: existing.unwrap_or(path),
    })
}

/// The library path `name` means for a save: `Folder/Name`, or a bare name,
/// which is the loaded patch when it is that one's and else sits at the top.
/// Names that cannot be file names are refused.
fn named_path(patch_mgr: &PatchManager, name: &str) -> Result<LibraryPath, String> {
    if let Some(loaded) = patch_mgr.loaded_path()
        && loaded.name() == name
    {
        // A factory one is returned as it is, to be refused.
        return Ok(loaded);
    }
    let as_given = LibraryPath::parse(name).ok();
    if let Some(found) = as_given.and_then(|path| patch_mgr.existing(&path).cloned()) {
        return Ok(found);
    }
    new_path(&patch_mgr.snapshot(), name)
}

/// The path for something new, in the folder [`folder_path`] gives.
fn new_path(snapshot: &Snapshot, name: &str) -> Result<LibraryPath, String> {
    let (folder, leaf) = name.rsplit_once('/').unwrap_or(("", name));
    folder_path(snapshot, folder)?
        .join(leaf.trim().trim_end_matches(".json"))
        .map_err(|error| error.to_string())
}

/// The folder `name` means, taking those that exist as they are spelled.
fn folder_path(snapshot: &Snapshot, name: &str) -> Result<LibraryPath, String> {
    name.split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .try_fold(LibraryPath::root(), |folder, segment| {
            let existing = snapshot
                .folders()
                .iter()
                .find(|path| path.parent() == folder && path.name().eq_ignore_ascii_case(segment));
            match existing {
                Some(path) => Ok(path.clone()),
                None => folder.join(segment),
            }
        })
        .map_err(|error| error.to_string())
}

/// Finds a folder by its path, ignoring case; "" is the top one.
fn find_folder(snapshot: &Snapshot, name: &str) -> Result<LibraryPath, String> {
    let wanted = name.trim().trim_matches('/');
    if wanted.is_empty() {
        return Ok(LibraryPath::root());
    }
    let folders = snapshot.folders();
    folders
        .iter()
        .find(|path| path.as_str() == wanted)
        .or_else(|| {
            folders
                .iter()
                .find(|path| path.as_str().eq_ignore_ascii_case(wanted))
        })
        .cloned()
        .ok_or_else(|| format!("No folder {wanted:?}; list_patches gives the folders"))
}

fn create_folder(ctx: &mut McpContext<'_>, path: &str) -> Result<Value, String> {
    ctx.patch_mgr.refresh();
    let trimmed = path.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Err("Folder path must not be empty".into());
    }
    let path = new_path(&ctx.patch_mgr.snapshot(), trimmed)?;
    let created = ctx
        .patch_mgr
        .create_folder(&path)
        .map_err(|error| error.to_string())?;
    Ok(json!({ "folder": created }))
}

fn move_patch(ctx: &mut McpContext<'_>, from: &str, to: &str) -> Result<Value, String> {
    ctx.patch_mgr.refresh();
    let snapshot = ctx.patch_mgr.snapshot();
    let item = find_item(ctx.patch_mgr, from)?;
    if item.path.is_factory() {
        return Err(format!(
            "\"{}\" is factory content, which is read-only",
            item.path
        ));
    }
    if !ctx.allow_overwrite && !made_by_ai(ctx.patch_mgr, &snapshot, &item) {
        return Err(format!(
            "Moving or renaming \"{}\", which holds what an AI did not create, needs \"Allow the AI to overwrite existing patches\" in the app's Settings > MCP server; ask the user",
            item.path
        ));
    }
    let to = to.trim();
    let destination = match to.strip_suffix('/') {
        Some(folder) => folder_path(&snapshot, folder)?
            .join(item.path.name())
            .map_err(|error| error.to_string())?,
        None => new_path(&snapshot, to)?,
    };
    let destination = ctx
        .patch_mgr
        .library
        .move_item(item.kind, &item.path, &destination)
        .map_err(|error| error.to_string())?;
    let reply = json!({ "moved": item.path, "to": destination });
    follow(
        ctx,
        Change::Moved {
            item,
            to: destination,
        },
    );
    Ok(reply)
}

fn delete_patch(ctx: &mut McpContext<'_>, name: &str) -> Result<Value, String> {
    ctx.patch_mgr.refresh();
    let name = resolve_patch_name(ctx.patch_mgr, name)?;
    let path = LibraryPath::parse(&name).map_err(|error| error.to_string())?;
    if !ctx.patch_mgr.library.is_ai_made(&path) {
        return Err(format!(
            "\"{path}\" was not created by an AI, so only the user can delete it, in the app's patch browser"
        ));
    }
    ctx.patch_mgr
        .library
        .trash(ItemKind::Patch, &path)
        .map_err(|error| error.to_string())?;
    let reply = json!({
        "deleted": path,
        "note": "It is in the trash, from which the user can restore it in the app.",
    });
    follow(ctx, Change::Trashed(Item::patch(path)));
    Ok(reply)
}

/// The patch at `name`, else the folder there, else the only patch of that name.
/// A trailing '/' means the folder.
fn find_item(patch_mgr: &PatchManager, name: &str) -> Result<Item, String> {
    let trimmed = name.trim();
    let folder_only = trimmed.ends_with('/');
    let patch = patch_mgr.resolve(trimmed).ok();
    if !folder_only
        && let Some(path) = &patch
        && path.as_str().eq_ignore_ascii_case(trimmed)
    {
        return Ok(Item::patch(path.clone()));
    }
    let folder = find_folder(&patch_mgr.snapshot(), trimmed);
    match folder {
        Ok(folder) if !folder.is_root() => Ok(Item::folder(folder)),
        _ if folder_only => Err(format!("No folder {trimmed:?}")),
        _ => {
            let name = resolve_patch_name(patch_mgr, trimmed)?;
            LibraryPath::parse(&name)
                .map(Item::patch)
                .map_err(|error| error.to_string())
        }
    }
}

/// Whether `item` is an AI's to move: a patch it created, or a folder holding
/// no other patches.
fn made_by_ai(patch_mgr: &PatchManager, snapshot: &Snapshot, item: &Item) -> bool {
    match item.kind {
        ItemKind::Patch => patch_mgr.library.is_ai_made(&item.path),
        ItemKind::Folder => snapshot
            .patches()
            .iter()
            .filter(|path| path.parent().is_within(&item.path))
            .all(|path| patch_mgr.library.is_ai_made(path)),
    }
}

/// Takes in a moved or trashed item.
fn follow(ctx: &mut McpContext<'_>, change: Change) {
    ctx.patch_mgr.follow(&change);
    *ctx.created_patches = std::mem::take(ctx.created_patches)
        .into_iter()
        .filter_map(|name| {
            let path = LibraryPath::parse(&name).ok()?;
            change
                .follow(&Item::patch(path))
                .map(|path| path.to_string())
        })
        .collect();
    ctx.patch_mgr.refresh();
    ctx.changes.push(change);
}

fn write_named_patch(ctx: &mut McpContext<'_>, target: &SaveTarget) -> Result<(), String> {
    let existed = ctx.patch_mgr.existing(&target.path).is_some();
    ctx.patch.layer_a.name = target.display_name.clone();
    let written = ctx
        .patch_mgr
        .save_program(&target.path, ctx.patch)
        .map_err(|error| format!("Could not save \"{}\": {error}", target.path))?;
    ctx.created_patches.insert(written.to_string());
    if !existed {
        // Only what the AI made is for the app to delete, not what it replaced.
        ctx.patch_mgr.mark_ai_created(&written);
    }
    Ok(())
}

fn set_modulation(
    ctx: &mut McpContext<'_>,
    layer: LayerChoice,
    route: ModRoute,
    source: ModSource,
    destination: ModDestination,
    amount: f32,
) -> Value {
    let layer = layer.resolve(*ctx.edit_layer);
    let amount = amount.clamp(-1.0, 1.0);
    let enabled = destination != ModDestination::Off
        && (matches!(route, ModRoute::Dedicated(_)) || source != ModSource::Off);
    ctx.patch
        .layer_mut(layer)
        .set_modulation(route, enabled, source, destination, amount);
    if let Some(engine) = ctx.engine() {
        engine.set_layer_modulation(layer, route, enabled, source, destination, amount);
    }
    json!({
        "layer": layer_label(layer),
        "slot": route_name(route),
        "enabled": enabled,
        "routes": modulation_routes(ctx.patch.layer(layer)),
    })
}

fn get_sequence(ctx: &McpContext<'_>, layer: LayerChoice) -> Value {
    let layer = layer.resolve(*ctx.edit_layer);
    let patch_layer = ctx.patch.layer(layer);
    let mut view = sequence_json(&patch_layer.sequence);
    view["layer"] = json!(layer_label(layer));
    view["tempo"] = tempo_json(patch_layer);
    view
}

fn edit_sequence(ctx: &mut McpContext<'_>, layer: LayerChoice, edit: &SequenceEdit) -> Value {
    let layer = layer.resolve(*ctx.edit_layer);
    let target = LayerTarget::Explicit(layer.into());
    match edit {
        SequenceEdit::ClearPoly | SequenceEdit::ClearGated => {
            let section = if matches!(edit, SequenceEdit::ClearPoly) {
                SequenceClear::Polyphonic
            } else {
                SequenceClear::Gated
            };
            let cleared = edit.apply(&ctx.patch.layer(layer).sequence);
            ctx.patch.layer_mut(layer).sequence = cleared;
            if let Some(engine) = ctx.engine() {
                engine.clear_sequence(target, section);
            }
        }
        _ => {
            let current = ctx.patch.layer(layer).sequence;
            let next = edit.apply(&current);
            for update in sequence_updates(&current, &next) {
                ctx.patch.layer_mut(layer).sequence.apply(update);
                if let Some(engine) = ctx.engine() {
                    engine.set_sequence(target, update);
                }
            }
        }
    }
    get_sequence(ctx, LayerChoice::from(layer))
}

fn transport(ctx: &McpContext<'_>, layer: Option<LayerChoice>, command: TransportCommand) -> Value {
    let running = command == TransportCommand::Start;
    match layer {
        None => ctx
            .engine
            .set_patch_sequencers_running(ctx.patch.mode, *ctx.edit_layer, running),
        Some(choice) => ctx.engine.set_sequencer_running(
            LayerTarget::Explicit(choice.resolve(*ctx.edit_layer).into()),
            running,
        ),
    }
    json!({ "running": running })
}

fn snapshot(ctx: &mut McpContext<'_>, source: PatchSource) -> Result<RenderSnapshot, String> {
    let mut edit_layer = *ctx.edit_layer;
    let mut filter_type = *ctx.filter_type;
    let (patch, name) = match source {
        PatchSource::Current => (ctx.patch.clone(), current_name(ctx)),
        PatchSource::Named(name) if ctx.buffers.peek(name.trim()).is_some() => {
            let buffer = ctx.buffers.peek(name.trim()).expect("checked above");
            edit_layer = buffer.edit_layer;
            filter_type = buffer.filter_type;
            (buffer.patch, format!("{} ({})", buffer.name, name.trim()))
        }
        PatchSource::Named(name) => {
            ctx.patch_mgr.refresh();
            let file_name = resolve_patch_name(ctx.patch_mgr, &name)?;
            let patch = ctx
                .patch_mgr
                .load_patch(&file_name)
                .ok_or_else(|| format!("Patch {file_name:?} could not be read"))?;
            (patch, file_name)
        }
    };
    Ok(RenderSnapshot {
        patch,
        name,
        edit_layer,
        filter_type,
        filter_oversampling: ctx.filter_oversampling,
        reverb_algorithm: ctx.reverb_algorithm,
        source_engine: ctx.params_state.source_engine,
        blep_method: ctx.params_state.blep_method,
        measured_bank: ctx.params_state.measured_bank,
        sample_rate: if ctx.sample_rate > 0 {
            ctx.sample_rate
        } else {
            FALLBACK_SAMPLE_RATE
        },
        render_threads: ctx.render_threads,
    })
}

/// Empties both sequencers and turns the arpeggiators off: what is left is the tone.
fn strip_to_tone(patch: &mut Patch) {
    for layer in [LayerId::A, LayerId::B] {
        let patch_layer = patch.layer_mut(layer);
        patch_layer.sequence = Default::default();
        patch_layer.arp.enabled = false;
    }
}

fn new_buffer(
    ctx: &mut McpContext<'_>,
    from: BufferFrom,
    tone_only: bool,
) -> Result<Value, String> {
    let (mut patch, edit_layer, name) = match from {
        BufferFrom::Current => (ctx.patch.clone(), *ctx.edit_layer, current_name(ctx)),
        BufferFrom::Init => (Patch::default(), LayerId::A, "init".to_owned()),
        BufferFrom::Named(name) => {
            ctx.patch_mgr.refresh();
            let file_name = resolve_patch_name(ctx.patch_mgr, &name)?;
            let patch = ctx
                .patch_mgr
                .load_patch(&file_name)
                .ok_or_else(|| format!("Patch {file_name:?} could not be read"))?;
            (patch, LayerId::A, file_name)
        }
    };
    if tone_only {
        strip_to_tone(&mut patch);
    }
    let mode = layer_mode_label(patch.mode);
    let id = ctx.buffers.create(Buffer::new(
        patch,
        edit_layer,
        *ctx.filter_type,
        name.clone(),
    ));
    Ok(json!({
        "buffer": id,
        "from": name,
        "scope": if tone_only { "tone" } else { "program" },
        "layer_mode": mode,
        "note": "Edit it with the buffer argument of the editing tools, render_preview and compare it with source set to this id, and apply_buffer when it is ready. The live synth does not change until then.",
    }))
}

fn apply_buffer(ctx: &mut McpContext<'_>, id: &str) -> Result<Value, String> {
    let buffer = ctx.buffers.take(id)?;
    let copy = buffer.clone();
    ctx.buffers.put(id, buffer);
    let mut summary = apply_patch(ctx, copy.patch, copy.edit_layer, copy.filter_type);
    summary["applied_buffer"] = json!(id);
    Ok(summary)
}

/// Runs an editing operation on a buffer.
fn in_buffer(ctx: &mut McpContext<'_>, id: &str, op: McpOp) -> Result<Value, String> {
    let mut buffer = ctx.buffers.take(id)?;
    let result = run_on_buffer(ctx, id, &mut buffer, op);
    ctx.buffers.put(id, buffer);
    result
}

fn run_on_buffer(
    ctx: &mut McpContext<'_>,
    id: &str,
    buffer: &mut Buffer,
    op: McpOp,
) -> Result<Value, String> {
    if let McpOp::SavePatch { name, overwrite } = op {
        return save_buffer(ctx, id, buffer, name.as_deref(), overwrite);
    }
    if !matches!(
        op,
        McpOp::GetPatch { .. }
            | McpOp::SetParams { .. }
            | McpOp::SetLayerSetup(_)
            | McpOp::InitPatch { .. }
            | McpOp::SetModulation { .. }
            | McpOp::GetSequence { .. }
            | McpOp::EditSequence { .. }
    ) {
        return Err("That tool works on the live synth only".to_owned());
    }
    let mut params_state = ctx.params_state.clone();
    let mut no_buffers = Buffers::default();
    let mut inner = McpContext {
        patch: &mut buffer.patch,
        edit_layer: &mut buffer.edit_layer,
        patch_mgr: &mut *ctx.patch_mgr,
        engine: ctx.engine,
        params_state: &mut params_state,
        filter_type: &mut buffer.filter_type,
        muted: ctx.muted,
        filter_oversampling: ctx.filter_oversampling,
        reverb_algorithm: ctx.reverb_algorithm,
        sample_rate: ctx.sample_rate,
        render_threads: ctx.render_threads,
        allow_overwrite: ctx.allow_overwrite,
        created_patches: &mut *ctx.created_patches,
        buffers: &mut no_buffers,
        changes: &mut *ctx.changes,
        live: false,
    };
    let McpReply::Json(mut value) = handle(&mut inner, op)? else {
        return Err("That tool works on the live synth only".to_owned());
    };
    if let Some(object) = value.as_object_mut() {
        object.insert("buffer".into(), json!(id));
        if object.remove("modified").is_some() {
            object.insert("name".into(), json!(buffer.name));
        }
    }
    Ok(value)
}

/// Writes a buffer to the patch folder without touching the live program.
fn save_buffer(
    ctx: &mut McpContext<'_>,
    id: &str,
    buffer: &mut Buffer,
    name: Option<&str>,
    overwrite: bool,
) -> Result<Value, String> {
    let name = name
        .map(str::to_owned)
        .filter(|name| !name.trim().is_empty())
        .ok_or("Give a name to save the buffer under")?;
    let target = save_target(ctx, &name, overwrite)?;
    let existed = ctx.patch_mgr.existing(&target.path).is_some();
    buffer.patch.layer_a.name = target.display_name.clone();
    let written = ctx
        .patch_mgr
        .write_patch(&target.path, &buffer.patch)
        .map_err(|error| format!("Could not save \"{}\": {error}", target.path))?;
    ctx.created_patches.insert(written.to_string());
    if !existed {
        ctx.patch_mgr.mark_ai_created(&written);
    }
    buffer.name = written.to_string();
    Ok(json!({
        "saved": buffer.name,
        "buffer": id,
        "note": "The live synth was not changed; apply_buffer to hear it.",
    }))
}

/// Names, topology, and save state of the live program.
fn patch_summary(ctx: &McpContext<'_>) -> Value {
    let patch = &*ctx.patch;
    json!({
        "name": current_name(ctx),
        "modified": ctx.patch_mgr.is_program_modified(patch),
        "layer_mode": layer_mode_label(patch.mode),
        "split_point": {
            "note": patch.split_point,
            "name": note_name(patch.split_point),
        },
        "edit_layer": layer_label(*ctx.edit_layer),
        "layer_names": {
            "A": patch.layer_a.name.as_str(),
            "B": patch.layer_b.name.as_str(),
        },
        "filter_model": ctx.filter_type.name(),
        "master_volume": ctx.params_state.master_volume,
    })
}

fn tempo_json(layer: &LayerPatch) -> Value {
    json!({
        "bpm": layer.bpm,
        "clock_divide": synth_prophet::rev2::ParamId::Layer(synth_prophet::rev2::LayerParam::ClockDivide)
            .spec()
            .choice_label(layer.clock_divide.index()),
    })
}

fn current_name(ctx: &McpContext<'_>) -> String {
    let loaded = ctx.patch_mgr.loaded_name.trim();
    if loaded.is_empty() {
        ctx.patch.layer_a.name.as_str().to_owned()
    } else {
        loaded.to_owned()
    }
}

/// Layers whose sound reaches the output in `mode`.
fn audible_layers(mode: LayerMode, edit_layer: LayerId) -> Vec<LayerId> {
    match mode {
        LayerMode::Normal => vec![edit_layer],
        LayerMode::Stack | LayerMode::Split => vec![LayerId::A, LayerId::B],
    }
}

/// Finds a stored patch by its path or unambiguous name, ignoring case.
fn resolve_patch_name(patch_mgr: &PatchManager, name: &str) -> Result<String, String> {
    let trimmed = name.trim().trim_end_matches(".json");
    patch_mgr
        .resolve(trimmed)
        .map(|path| path.to_string())
        .map_err(|error| match error {
            ResolveError::Ambiguous(paths) => format!(
                "Several patches are named {trimmed:?}; give the path: {}",
                quoted(&paths)
            ),
            ResolveError::NotFound { similar } if similar.is_empty() => {
                format!("No patch named {trimmed:?}; use list_patches to see what is stored")
            }
            ResolveError::NotFound { similar } => format!(
                "No patch named {trimmed:?}; similar names: {}",
                quoted(&similar)
            ),
        })
}

fn quoted(paths: &[LibraryPath]) -> String {
    let names: Vec<&str> = paths.iter().map(LibraryPath::as_str).collect();
    format!("{names:?}")
}

/// Rev2 program name: at most 20 printable ASCII characters.
fn display_name(name: &str) -> PatchName {
    let mut display = PatchName::new();
    for character in name.chars().filter(|c| (' '..='~').contains(c)) {
        if display.push(character).is_err() {
            break;
        }
    }
    display
}

fn layer_label(layer: LayerId) -> &'static str {
    match layer {
        LayerId::A => "A",
        LayerId::B => "B",
    }
}

fn layer_mode_label(mode: LayerMode) -> &'static str {
    match mode {
        LayerMode::Normal => "normal",
        LayerMode::Stack => "stack",
        LayerMode::Split => "split",
    }
}

impl From<LayerId> for LayerChoice {
    fn from(layer: LayerId) -> Self {
        match layer {
            LayerId::A => Self::A,
            LayerId::B => Self::B,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::json;

    use synth_core::dsp::{FilterOversampling, FilterType};
    use synth_desktop_core::library::ui::Change;
    use synth_prophet::rev2::{
        ArpParam, FilterParam, LayerId, LayerMode, ModDestination, ModRoute, ModSource, ParamId,
        Patch, PolyNote,
    };

    use crate::{
        engine::{AudioCommand, SynthEngineAudio, create_synth_engine_bridge},
        mcp::{
            bridge::{BufferFrom, LayerChoice, LayerSetup, McpOp, McpReply, PatchSource},
            buffers::Buffers,
            dispatch::{McpContext, display_name, handle},
            sequence::{NoteInput, PolyStepInput, SequenceEdit, build_poly},
        },
        patch_store::{PatchManager, factory_patch_path},
        render_threads::RenderThreads,
        ui::params::ParamsState,
    };

    #[test]
    fn set_params_updates_patch_and_engine_and_reports_values() {
        let mut fixture = Fixture::new();
        let reply = fixture.run(McpOp::SetParams {
            layer: LayerChoice::Edit,
            values: vec![
                (ParamId::Filter(FilterParam::Cutoff), 800.0),
                (ParamId::Arp(ArpParam::Enabled), 1.0),
            ],
        });
        assert_eq!(fixture.patch.layer_a.filter.cutoff, 800.0);
        assert!(fixture.patch.layer_a.arp.enabled);
        assert_eq!(reply["applied"]["filter_cutoff"], json!(800.0));
        assert_eq!(reply["applied"]["arp_enabled"], json!(true));
        assert_eq!(fixture.drain_commands(), 2);
    }

    #[test]
    fn layer_b_edits_leave_layer_a_alone() {
        let mut fixture = Fixture::new();
        fixture.run(McpOp::SetParams {
            layer: LayerChoice::B,
            values: vec![(ParamId::Filter(FilterParam::Cutoff), 300.0)],
        });
        assert_eq!(fixture.patch.layer_b.filter.cutoff, 300.0);
        assert_ne!(fixture.patch.layer_a.filter.cutoff, 300.0);
    }

    #[test]
    fn layer_setup_changes_mode_split_and_edit_layer() {
        let mut fixture = Fixture::new();
        let reply = fixture.run(McpOp::SetLayerSetup(LayerSetup {
            mode: Some(LayerMode::Split),
            split_point: Some(55),
            edit_layer: Some(LayerId::B),
            ..LayerSetup::default()
        }));
        assert_eq!(fixture.patch.mode, LayerMode::Split);
        assert_eq!(fixture.patch.split_point, 55);
        assert_eq!(fixture.edit_layer, LayerId::B);
        assert_eq!(reply["split_point"]["name"], "G2");
        let full = fixture.run(McpOp::GetPatch {
            layer: None,
            groups: None,
        });
        assert!(full["layers"]["A"].is_object() && full["layers"]["B"].is_object());
    }

    #[test]
    fn modulation_routes_enable_only_with_source_and_destination() {
        let mut fixture = Fixture::new();
        let reply = fixture.run(McpOp::SetModulation {
            layer: LayerChoice::Edit,
            route: ModRoute::Free(0),
            source: ModSource::Lfo1,
            destination: ModDestination::FilterCutoff,
            amount: 2.0,
        });
        assert_eq!(reply["enabled"], json!(true));
        let slot = fixture.patch.layer_a.mod_matrix.free_slots[0];
        assert!(slot.enabled);
        assert_eq!(slot.amount, 1.0, "amounts clamp to -1..1");

        let cleared = fixture.run(McpOp::SetModulation {
            layer: LayerChoice::Edit,
            route: ModRoute::Free(0),
            source: ModSource::Off,
            destination: ModDestination::Off,
            amount: 0.0,
        });
        assert_eq!(cleared["enabled"], json!(false));
    }

    #[test]
    fn sequence_edits_reach_the_patch_and_read_back() {
        let mut fixture = Fixture::new();
        let poly = build_poly(&[PolyStepInput {
            notes: vec![NoteInput::Name("E2".into())],
            ..PolyStepInput::default()
        }])
        .unwrap();
        let reply = fixture.run(McpOp::EditSequence {
            layer: LayerChoice::Edit,
            edit: SequenceEdit::Poly(Box::new(poly)),
        });
        assert_eq!(
            fixture.patch.layer_a.sequence.poly.steps[0].lanes[0].note,
            PolyNote::Note(52)
        );
        assert_eq!(reply["polyphonic"]["length"], 1);
        assert!(fixture.drain_commands() >= 1);

        fixture.run(McpOp::EditSequence {
            layer: LayerChoice::Edit,
            edit: SequenceEdit::ClearPoly,
        });
        assert!(fixture.patch.layer_a.sequence.poly.steps[0].is_reset());
    }

    #[test]
    fn a_tone_scope_saves_the_sound_without_sequences_or_arpeggio() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        fixture.patch.layer_a.filter.cutoff = 777.0;
        fixture.patch.layer_a.arp.enabled = true;
        let poly = build_poly(&[PolyStepInput {
            notes: vec![NoteInput::Name("E2".into())],
            ..PolyStepInput::default()
        }])
        .unwrap();
        fixture.run(McpOp::EditSequence {
            layer: LayerChoice::Edit,
            edit: SequenceEdit::Poly(Box::new(poly)),
        });
        fixture.run(McpOp::NewPatch {
            name: "U10-Tone".into(),
            from_current: true,
            tone_only: true,
        });
        assert!(dir.path().join("patches/U10-Tone.json").exists());
        assert_eq!(fixture.patch.layer_a.filter.cutoff, 777.0);
        assert!(!fixture.patch.layer_a.arp.enabled);
        assert!(fixture.patch.layer_a.sequence.poly.steps[0].is_reset());
    }

    fn buffer_id(reply: &serde_json::Value) -> String {
        reply["buffer"].as_str().expect("a buffer id").to_owned()
    }

    #[test]
    fn a_buffer_is_edited_and_rendered_while_the_live_sound_stays_and_apply_replaces_it() {
        let mut fixture = Fixture::new();
        fixture.patch.layer_a.filter.cutoff = 1234.0;
        let opened = fixture.run(McpOp::NewBuffer {
            from: BufferFrom::Current,
            tone_only: false,
        });
        let id = buffer_id(&opened);
        fixture.drain_commands();

        let reply = fixture.run(McpOp::InBuffer {
            buffer: id.clone(),
            op: Box::new(McpOp::SetParams {
                layer: LayerChoice::Edit,
                values: vec![(ParamId::Filter(FilterParam::Cutoff), 400.0)],
            }),
        });
        assert_eq!(reply["buffer"], json!(id));
        assert_eq!(
            fixture.patch.layer_a.filter.cutoff, 1234.0,
            "live is untouched"
        );
        assert_eq!(fixture.drain_commands(), 0, "nothing reaches the engine");

        // A render of the buffer sees the edit, one of the live sound does not.
        let rendered = match fixture
            .try_run_reply(McpOp::Snapshot {
                source: PatchSource::Named(id.clone()),
            })
            .unwrap()
        {
            McpReply::Snapshot(snapshot) => snapshot,
            McpReply::Json(_) => panic!("expected a snapshot"),
        };
        assert_eq!(rendered.patch.layer_a.filter.cutoff, 400.0);

        fixture.run(McpOp::ApplyBuffer {
            buffer: id.clone(),
            label: Some("darker".into()),
        });
        assert_eq!(fixture.patch.layer_a.filter.cutoff, 400.0);
        // The buffer stays open as the base of the next round.
        let again = fixture.run(McpOp::InBuffer {
            buffer: id,
            op: Box::new(McpOp::GetPatch {
                layer: None,
                groups: Some(Vec::new()),
            }),
        });
        assert!(again["buffer"].is_string());
    }

    #[test]
    fn a_tone_buffer_has_no_sequences_and_saving_it_leaves_the_live_sound_and_library_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        fixture.patch.layer_a.filter.cutoff = 777.0;
        fixture.patch.layer_a.arp.enabled = true;
        let poly = build_poly(&[PolyStepInput {
            notes: vec![NoteInput::Name("E2".into())],
            ..PolyStepInput::default()
        }])
        .unwrap();
        fixture.run(McpOp::EditSequence {
            layer: LayerChoice::Edit,
            edit: SequenceEdit::Poly(Box::new(poly)),
        });
        let id = buffer_id(&fixture.run(McpOp::NewBuffer {
            from: BufferFrom::Current,
            tone_only: true,
        }));
        let saved = fixture.run(McpOp::InBuffer {
            buffer: id,
            op: Box::new(McpOp::SavePatch {
                name: Some("U10-Tone".into()),
                overwrite: false,
            }),
        });
        assert_eq!(saved["saved"], "U10-Tone");
        assert!(dir.path().join("patches/U10-Tone.json").exists());
        assert!(fixture.patch_mgr.is_ai_created("U10-Tone"));
        // The live program keeps its sequence, arpeggiator and loaded name.
        assert!(fixture.patch.layer_a.arp.enabled);
        assert!(!fixture.patch.layer_a.sequence.poly.steps[0].is_reset());
        assert_eq!(fixture.patch_mgr.loaded_name, "");
        // The preset on disk has none of them.
        let stored = fixture.patch_mgr.load_patch("U10-Tone").unwrap();
        assert!(!stored.layer_a.arp.enabled);
        assert!(stored.layer_a.sequence.poly.steps[0].is_reset());
        assert_eq!(stored.layer_a.filter.cutoff, 777.0);
    }

    #[test]
    fn buffers_refuse_live_only_operations_and_unknown_ids() {
        let mut fixture = Fixture::new();
        let id = buffer_id(&fixture.run(McpOp::NewBuffer {
            from: BufferFrom::Init,
            tone_only: false,
        }));
        let live_only = fixture.try_run(McpOp::InBuffer {
            buffer: id,
            op: Box::new(McpOp::AllNotesOff),
        });
        assert!(live_only.unwrap_err().contains("live synth only"));
        let missing = fixture.try_run(McpOp::InBuffer {
            buffer: "buf99".into(),
            op: Box::new(McpOp::GetPatch {
                layer: None,
                groups: None,
            }),
        });
        assert!(missing.unwrap_err().contains("new_buffer"));
    }

    #[test]
    fn only_new_files_are_marked_as_made_by_the_ai() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        fixture.run(McpOp::NewPatch {
            name: "U10-Idea".into(),
            from_current: false,
            tone_only: false,
        });
        assert!(fixture.patch_mgr.is_ai_created("U10-Idea"));

        std::fs::write(dir.path().join("patches/Mine.json"), "{}").unwrap();
        fixture.allow_overwrite = true;
        fixture.run(McpOp::SavePatch {
            name: Some("Mine".into()),
            overwrite: true,
        });
        assert!(
            !fixture.patch_mgr.is_ai_created("Mine"),
            "a replaced patch of the user's stays theirs"
        );
    }

    #[test]
    fn saving_refuses_factory_names_and_existing_patches() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        let factory = fixture.try_run(McpOp::NewPatch {
            name: "factory/Mine".into(),
            from_current: false,
            tone_only: false,
        });
        assert!(factory.unwrap_err().contains("factory"));
        // Nor may the loaded factory patch be saved over.
        let slot = factory_patch_path(1, 1, "Pad").unwrap();
        fixture.patch_mgr.import(&slot, &Patch::default()).unwrap();
        fixture.patch_mgr.refresh();
        fixture.run(McpOp::LoadPatch {
            name: "F1-001-Pad".into(),
        });
        for name in [None, Some("F1-001-Pad".into())] {
            let refused = fixture.try_run(McpOp::SavePatch {
                name,
                overwrite: true,
            });
            assert!(refused.unwrap_err().contains("read-only"));
        }

        fixture.run(McpOp::NewPatch {
            name: "U10-Test1".into(),
            from_current: false,
            tone_only: false,
        });
        assert!(dir.path().join("patches/U10-Test1.json").exists());
        assert_eq!(fixture.patch.layer_a.name.as_str(), "U10-Test1");
        // Patches made over MCP this session can be saved again.
        fixture.run(McpOp::SavePatch {
            name: None,
            overwrite: false,
        });

        std::fs::write(dir.path().join("patches/Mine.json"), "{}").unwrap();
        let existing = fixture.try_run(McpOp::SavePatch {
            name: Some("Mine".into()),
            overwrite: true,
        });
        assert!(existing.unwrap_err().contains("overwrite existing patches"));
        fixture.allow_overwrite = true;
        let refused = fixture.try_run(McpOp::SavePatch {
            name: Some("Mine".into()),
            overwrite: false,
        });
        assert!(refused.unwrap_err().contains("overwrite: true"));
        fixture.run(McpOp::SavePatch {
            name: Some("Mine".into()),
            overwrite: true,
        });
    }

    #[test]
    fn a_save_name_may_give_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        fixture.run(McpOp::SavePatch {
            name: Some("My Bass/Deep one".into()),
            overwrite: false,
        });
        assert!(dir.path().join("patches/My Bass/Deep one.json").exists());
        assert_eq!(fixture.patch_mgr.loaded_name, "My Bass/Deep one");
        // The loaded patch's own name means that patch, wherever it is.
        fixture.run(McpOp::SavePatch {
            name: Some("Deep one".into()),
            overwrite: false,
        });
        assert_eq!(fixture.patch_mgr.loaded_name, "My Bass/Deep one");
        assert!(!dir.path().join("patches/Deep one.json").exists());
        // What cannot be a file name is refused, not rewritten.
        let refused = fixture.try_run(McpOp::SavePatch {
            name: Some("Lead: soft".into()),
            overwrite: false,
        });
        assert!(refused.is_err());
    }

    #[test]
    fn loading_resolves_names_case_insensitively() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        fixture.patch.layer_a.filter.cutoff = 1234.0;
        fixture.run(McpOp::SavePatch {
            name: Some("U08-Brass2".into()),
            overwrite: false,
        });
        fixture.run(McpOp::InitPatch { layer: None });
        let reply = fixture.run(McpOp::LoadPatch {
            name: "u08-brass2".into(),
        });
        assert_eq!(reply["name"], "U08-Brass2");
        assert_eq!(fixture.patch.layer_a.filter.cutoff, 1234.0);
        let missing = fixture.try_run(McpOp::LoadPatch {
            name: "Brass".into(),
        });
        assert!(missing.unwrap_err().contains("U08-Brass2"));
    }

    #[test]
    fn patches_are_listed_by_folder() {
        let mut fixture = Fixture::new();
        for name in ["Keys", "Bass/Deep", "Bass/Sub/Deeper"] {
            fixture.run(McpOp::SavePatch {
                name: Some(name.into()),
                overwrite: false,
            });
        }
        let mut list = |folder: Option<&str>, recursive| {
            fixture.run(McpOp::ListPatches {
                filter: None,
                folder: folder.map(Into::into),
                recursive,
            })
        };
        let all = list(None, true);
        assert_eq!(all["total"], 3);
        let top = list(None, false);
        assert_eq!(top["names"], json!(["Keys"]));
        assert_eq!(top["folders"], json!([{ "path": "Bass", "patches": 2 }]));
        let bass = list(Some("bass/"), false);
        assert_eq!(bass["names"], json!(["Bass/Deep"]));
        assert_eq!(bass["folders"][0]["path"], "Bass/Sub");
    }

    #[test]
    fn folders_the_user_made_keep_their_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        std::fs::create_dir_all(dir.path().join("patches/My sounds")).unwrap();
        fixture.run(McpOp::SavePatch {
            name: Some("my sounds/Soft pad".into()),
            overwrite: false,
        });
        assert_eq!(fixture.patch_mgr.loaded_name, "My sounds/Soft pad");
        let made = fixture.run(McpOp::CreateFolder {
            path: "My sounds/More pads".into(),
        });
        assert_eq!(made["folder"], "My sounds/More pads");
        let factory = fixture.try_run(McpOp::CreateFolder {
            path: "Factory/Mine".into(),
        });
        assert!(factory.is_err());
    }

    #[test]
    fn moving_what_the_ai_did_not_make_needs_the_setting() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        std::fs::create_dir_all(dir.path().join("patches/Mine")).unwrap();
        std::fs::write(dir.path().join("patches/Mine/Pad.json"), "{}").unwrap();
        fixture.run(McpOp::SavePatch {
            name: Some("Idea".into()),
            overwrite: false,
        });

        // Its own patch moves freely, and stays the loaded one.
        fixture.run(McpOp::MovePatch {
            from: "Idea".into(),
            to: "Ideas/".into(),
        });
        assert_eq!(fixture.patch_mgr.loaded_name, "Ideas/Idea");
        fixture.run(McpOp::MovePatch {
            from: "Ideas/".into(),
            to: "Kept".into(),
        });
        assert_eq!(fixture.patch_mgr.loaded_name, "Kept/Idea");
        assert_eq!(fixture.changes.len(), 2);
        // It can still be saved again without asking.
        fixture.run(McpOp::SavePatch {
            name: None,
            overwrite: false,
        });

        for from in ["Mine/Pad", "Mine"] {
            let refused = fixture.try_run(McpOp::MovePatch {
                from: from.into(),
                to: "Other".into(),
            });
            assert!(refused.unwrap_err().contains("overwrite existing patches"));
        }
        fixture.allow_overwrite = true;
        let taken = fixture.try_run(McpOp::MovePatch {
            from: "Mine/Pad".into(),
            to: "Kept/Idea".into(),
        });
        assert!(taken.is_err());
        fixture.run(McpOp::MovePatch {
            from: "Mine/Pad".into(),
            to: "Kept/".into(),
        });
        assert!(dir.path().join("patches/Kept/Pad.json").exists());
    }

    #[test]
    fn only_patches_an_ai_created_can_be_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut fixture = Fixture::with_patch_dir(dir.path());
        std::fs::write(dir.path().join("patches/Mine.json"), "{}").unwrap();
        fixture.run(McpOp::SavePatch {
            name: Some("Ideas/Idea".into()),
            overwrite: false,
        });
        fixture.allow_overwrite = true;
        let refused = fixture.try_run(McpOp::DeletePatch {
            name: "Mine".into(),
        });
        assert!(refused.unwrap_err().contains("only the user"));

        fixture.run(McpOp::DeletePatch {
            name: "Idea".into(),
        });
        assert!(!dir.path().join("patches/Ideas/Idea.json").exists());
        assert_eq!(fixture.patch_mgr.loaded_name, "");
        assert_eq!(fixture.patch_mgr.snapshot().trash().len(), 1);
    }

    #[test]
    fn snapshots_carry_engine_settings() {
        let mut fixture = Fixture::new();
        fixture.patch.layer_a.filter.cutoff = 500.0;
        let mut ctx = fixture.context();
        let McpReply::Snapshot(snapshot) = handle(
            &mut ctx,
            McpOp::Snapshot {
                source: PatchSource::Current,
            },
        )
        .unwrap() else {
            panic!("expected a snapshot");
        };
        assert_eq!(snapshot.patch.layer_a.filter.cutoff, 500.0);
        assert_eq!(snapshot.sample_rate, 48_000);
    }

    #[test]
    fn display_names_fit_the_rev2_limit() {
        assert_eq!(display_name("U10-Test1").as_str(), "U10-Test1");
        assert_eq!(
            display_name("A very long patch name indeed").as_str(),
            "A very long patch na"
        );
        assert_eq!(display_name("Pluck ♪").as_str(), "Pluck ");
    }

    struct Fixture {
        patch: Patch,
        edit_layer: LayerId,
        patch_mgr: PatchManager,
        audio: SynthEngineAudio,
        control: crate::engine::SynthEngineControl,
        params_state: ParamsState,
        filter_type: FilterType,
        allow_overwrite: bool,
        created: BTreeSet<String>,
        buffers: Buffers,
        changes: Vec<Change>,
        /// The library of a fixture given no folder.
        _library_dir: Option<tempfile::TempDir>,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut fixture = Self::with_patch_dir(dir.path());
            fixture._library_dir = Some(dir);
            fixture
        }

        fn with_patch_dir(dir: &std::path::Path) -> Self {
            let (audio, bridge) = create_synth_engine_bridge(8);
            Self {
                patch: Patch::default(),
                edit_layer: LayerId::A,
                patch_mgr: PatchManager::at(dir),
                audio,
                control: bridge.control,
                params_state: ParamsState::default(),
                filter_type: FilterType::default(),
                allow_overwrite: false,
                created: BTreeSet::new(),
                buffers: Buffers::default(),
                changes: Vec::new(),
                _library_dir: None,
            }
        }

        fn context(&mut self) -> McpContext<'_> {
            McpContext {
                patch: &mut self.patch,
                edit_layer: &mut self.edit_layer,
                patch_mgr: &mut self.patch_mgr,
                engine: &self.control,
                params_state: &mut self.params_state,
                filter_type: &mut self.filter_type,
                muted: false,
                filter_oversampling: FilterOversampling::Auto,
                reverb_algorithm: Default::default(),
                sample_rate: 0,
                render_threads: RenderThreads::AUTO,
                allow_overwrite: self.allow_overwrite,
                created_patches: &mut self.created,
                buffers: &mut self.buffers,
                changes: &mut self.changes,
                live: true,
            }
        }

        fn try_run(&mut self, op: McpOp) -> Result<serde_json::Value, String> {
            let mut ctx = self.context();
            match handle(&mut ctx, op)? {
                McpReply::Json(value) => Ok(value),
                McpReply::Snapshot(_) => panic!("unexpected snapshot"),
            }
        }

        fn try_run_reply(&mut self, op: McpOp) -> Result<McpReply, String> {
            let mut ctx = self.context();
            handle(&mut ctx, op)
        }

        fn run(&mut self, op: McpOp) -> serde_json::Value {
            self.try_run(op).unwrap()
        }

        fn drain_commands(&mut self) -> usize {
            let mut count = 0;
            self.audio.control.drain(|command| {
                if matches!(command, AudioCommand::Control(_)) {
                    count += 1;
                }
            });
            count
        }
    }
}
