//! What the tools do to the live sound and the library, on the UI thread.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use synth_chimera::{PARAMS, ParamId, Patch};
use synth_core::param::ParamKind;
use synth_desktop_core::{library::LibraryPath, mcp::round_sig};

use crate::{engine::EngineControl, patches::Patches};

/// Operations that touch app state and therefore run on the UI thread.
#[derive(Debug, Clone, PartialEq)]
pub enum McpOp {
    GetPatch,
    SetParams(Vec<(ParamId, f32)>),
    ListPatches {
        filter: Option<String>,
    },
    LoadPatch {
        name: String,
    },
    SavePatch {
        name: Option<String>,
        overwrite: bool,
    },
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    /// What an offline render needs: the live sound, or a saved one.
    Snapshot {
        name: Option<String>,
    },
}

#[derive(Debug)]
pub enum McpReply {
    Json(Value),
    Snapshot {
        patch: Box<Patch>,
        name: String,
        sample_rate: u32,
    },
}

/// The app state the operations work on.
pub struct McpContext<'a> {
    pub patch: &'a mut Patch,
    pub patches: &'a mut Patches,
    pub control: &'a EngineControl,
    pub sample_rate: u32,
    /// Whether a patch that was there before may be replaced.
    pub allow_overwrite: bool,
    /// Patches saved through MCP since the app started, which may be replaced.
    pub created: &'a mut BTreeSet<String>,
}

pub fn dispatch(ctx: &mut McpContext<'_>, op: McpOp) -> Result<McpReply, String> {
    let json = match op {
        McpOp::GetPatch => patch_json(ctx),
        McpOp::SetParams(values) => {
            for (id, value) in values {
                ctx.patch.set_param(id, value);
                ctx.control.set_param(id, value);
            }
            patch_json(ctx)
        }
        McpOp::ListPatches { filter } => {
            ctx.patches.refresh();
            let filter = filter.unwrap_or_default().to_lowercase();
            let names: Vec<String> = ctx
                .patches
                .snapshot()
                .patches()
                .iter()
                .map(LibraryPath::to_string)
                .filter(|name| name.to_lowercase().contains(&filter))
                .collect();
            json!({ "patches": names })
        }
        McpOp::LoadPatch { name } => {
            ctx.patches.refresh();
            let path = ctx.patches.resolve(&name)?;
            let patch = ctx.patches.load(&path)?;
            *ctx.patch = patch;
            for id in ParamId::ALL {
                ctx.control.set_param(id, patch.param(id));
            }
            patch_json(ctx)
        }
        McpOp::SavePatch { name, overwrite } => {
            save(ctx, name.as_deref(), overwrite)?;
            patch_json(ctx)
        }
        McpOp::NoteOn { note, velocity } => {
            ctx.control.note_on(note, velocity);
            json!({})
        }
        McpOp::NoteOff { note } => {
            ctx.control.note_off(note);
            json!({})
        }
        McpOp::Snapshot { name } => {
            let (patch, name) = match name {
                Some(name) => {
                    ctx.patches.refresh();
                    let path = ctx.patches.resolve(&name)?;
                    (ctx.patches.read(&path)?, path.to_string())
                }
                None => (*ctx.patch, "current".to_owned()),
            };
            return Ok(McpReply::Snapshot {
                patch: Box::new(patch),
                name,
                sample_rate: ctx.sample_rate,
            });
        }
    };
    Ok(McpReply::Json(json))
}

fn save(ctx: &mut McpContext<'_>, name: Option<&str>, overwrite: bool) -> Result<(), String> {
    ctx.patches.refresh();
    let loaded = ctx.patches.loaded().cloned();
    let path = match name.map(str::trim).filter(|name| !name.is_empty()) {
        // The loaded patch's bare name means it, wherever it is; a factory
        // one cannot be written, so there the name makes a patch of the user's.
        Some(name) => match loaded.filter(|path| path.name() == name && !path.is_factory()) {
            Some(path) => path,
            None => LibraryPath::parse(name).map_err(|error| error.to_string())?,
        },
        None => loaded.ok_or("The current sound has no name yet; pass a name to save it")?,
    };
    if path.is_factory() {
        return Err(format!("\"{path}\" is factory content, which is read-only"));
    }
    let existing = ctx.patches.existing(&path).cloned();
    if let Some(found) = &existing
        && !ctx.created.contains(found.as_str())
    {
        if !overwrite {
            return Err(format!(
                "A patch named \"{found}\" already exists; pass overwrite: true to replace it, \
                 or pick another name"
            ));
        }
        if !ctx.allow_overwrite {
            return Err(format!(
                "Replacing the existing patch \"{found}\" needs \"Allow the AI to overwrite \
                 patches\" in the app's MCP settings; ask the user, or save under another name"
            ));
        }
    }
    let path = existing.unwrap_or(path);
    let is_new = !ctx.patches.exists(&path);
    let written = ctx
        .patches
        .save(&path, ctx.patch)
        .map_err(|error| error.to_string())?;
    ctx.patches.library.mark_ai_made(&written);
    if is_new {
        ctx.created.insert(written.to_string());
    }
    Ok(())
}

/// The live sound: its name and every parameter by key, engines by name and
/// switches as booleans.
fn patch_json(ctx: &McpContext<'_>) -> Value {
    let mut params = Map::new();
    for id in ParamId::ALL {
        params.insert(
            id.spec().key.to_owned(),
            param_json(id, ctx.patch.param(id)),
        );
    }
    json!({
        "name": ctx.patches.loaded().map(LibraryPath::to_string),
        "modified": ctx.patches.is_modified(ctx.patch),
        "params": params,
    })
}

pub fn param_json(id: ParamId, value: f32) -> Value {
    match id.spec().kind {
        ParamKind::Choice { label, .. } => json!(label(value as usize)),
        ParamKind::Toggle => json!(value >= 0.5),
        ParamKind::Continuous(_) => json!(round_sig(value)),
    }
}

/// The parameter a key names, for messages that list them all.
pub fn parse_key(key: &str) -> Result<ParamId, String> {
    PARAMS
        .from_key(key)
        .and_then(|spec| ParamId::from_index(spec.index))
        .ok_or_else(|| {
            let keys: Vec<&str> = ParamId::ALL.iter().map(|id| id.spec().key).collect();
            format!(
                "Unknown parameter {key:?}; the keys are {}",
                keys.join(", ")
            )
        })
}

#[cfg(test)]
mod tests {
    use synth_chimera::ResonatorEngine;

    use super::*;
    use crate::engine::{EngineAudio, create_engine_bridge};

    struct App {
        patch: Patch,
        patches: Patches,
        control: EngineControl,
        audio: EngineAudio,
        allow_overwrite: bool,
        created: BTreeSet<String>,
        _dir: tempfile::TempDir,
    }

    impl App {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (audio, bridge) = create_engine_bridge();
            Self {
                patch: Patch::default(),
                patches: Patches::open(dir.path()),
                control: bridge.control,
                audio,
                allow_overwrite: false,
                created: BTreeSet::new(),
                _dir: dir,
            }
        }

        fn run(&mut self, op: McpOp) -> Result<Value, String> {
            let mut ctx = McpContext {
                patch: &mut self.patch,
                patches: &mut self.patches,
                control: &self.control,
                sample_rate: 48_000,
                allow_overwrite: self.allow_overwrite,
                created: &mut self.created,
            };
            match dispatch(&mut ctx, op)? {
                McpReply::Json(value) => Ok(value),
                McpReply::Snapshot { .. } => Ok(Value::Null),
            }
        }

        fn save(&mut self, name: &str, overwrite: bool) -> Result<Value, String> {
            self.run(McpOp::SavePatch {
                name: Some(name.to_owned()),
                overwrite,
            })
        }
    }

    #[test]
    fn set_parameters_reach_the_panel_and_the_engine() {
        let mut app = App::new();

        let reply = app
            .run(McpOp::SetParams(vec![(ParamId::ResonatorEngine, 2.0)]))
            .unwrap();

        assert_eq!(reply["params"]["resonator_engine"], "Modal");
        assert_eq!(app.patch.resonator.engine, ResonatorEngine::Modal);
        assert!(app.audio.control.pop().is_ok());
    }

    #[test]
    fn only_its_own_patches_are_replaced_without_permission() {
        let mut app = App::new();
        app.patches
            .save(&LibraryPath::parse("Mine").unwrap(), &Patch::default())
            .unwrap();

        assert!(app.save("mine", false).is_err());
        assert!(app.save("mine", true).is_err());
        app.save("Theirs", false).unwrap();
        app.save("Theirs", false).unwrap();
        app.allow_overwrite = true;
        assert!(app.save("Mine", false).is_err());
        app.save("Mine", true).unwrap();
    }

    #[test]
    fn a_saved_patch_loads_back() {
        let mut app = App::new();
        app.run(McpOp::SetParams(vec![(ParamId::ResonatorDamping, 0.9)]))
            .unwrap();
        app.save("Bass/Thud", false).unwrap();
        app.run(McpOp::SetParams(vec![(ParamId::ResonatorDamping, 0.1)]))
            .unwrap();

        let reply = app
            .run(McpOp::LoadPatch {
                name: "thud".into(),
            })
            .unwrap();

        assert_eq!(app.patch.resonator.damping, 0.9);
        assert_eq!(reply["name"], "Bass/Thud");
        assert_eq!(reply["modified"], false);
    }

    #[test]
    fn a_factory_patch_is_saved_as_one_of_the_users() {
        let mut app = App::new();
        app.patches.install_factory().unwrap();
        let factory = LibraryPath::parse("Factory/Bass/Round Bass").unwrap();
        app.patches.load(&factory).unwrap();

        assert!(app.save("Factory/Bass/Round Bass", true).is_err());
        app.save("Round Bass", false).unwrap();

        assert_eq!(
            app.patches.loaded(),
            Some(&LibraryPath::parse("Round Bass").unwrap())
        );
    }
}
