//! The frozen parameter list and patch format of version 1: see "Frozen format"
//! in the crate's README.
//!
//! `golden/params-v1.txt` is the list of the parameters, one a line, and
//! `golden/patch-v1.chimera` a patch file with no value left at its default. A
//! failure here means that a saved patch, a controller map or a host would break.
//! Only a new parameter or a new choice at the end of its list may change these
//! files, by new lines and new ends of lines.

#![cfg(feature = "serde")]

mod common;

use serde::Serialize;
use synth_chimera::GlobalParam;
use synth_chimera::{
    ArpMode, BodyEngine, ClockDivision, DelaySync, ExciterEngine, GLOBAL_PARAMS, LfoWaveform,
    ModDestination, ModSource, PARAMS, PATCH_SCHEMA_VERSION, ParamId, Patch, PatchFile,
};
use synth_core::{
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    param::{ParamKind, ParamSpec},
};

const PARAM_LIST: &str = include_str!("golden/params-v1.txt");
const PATCH: &str = include_str!("golden/patch-v1.chimera");

fn read(json: &str) -> Patch {
    let file: PatchFile = serde_json::from_str(json).expect("a patch file");
    file.into_patch().expect("a version this build knows")
}

fn file_names<T: Serialize>(values: impl IntoIterator<Item = T>) -> Vec<String> {
    values
        .into_iter()
        .map(|value| serde_json::to_string(&value).unwrap().replace('"', ""))
        .collect()
}

/// What a file calls each choice, for the parameters that it holds by name.
/// The others are numbers or switches in a file.
fn choices_in_files(id: ParamId) -> Vec<String> {
    match id {
        ParamId::ExciterEngine => file_names(ExciterEngine::ALL),
        ParamId::BodyEngine => file_names(BodyEngine::ALL),
        ParamId::LfoWave => file_names((0..5).map(LfoWaveform::from_index)),
        ParamId::ArpMode => file_names((0..5).map(ArpMode::from_index)),
        ParamId::ClockDivide => file_names((0..13).map(ClockDivision::from_index)),
        ParamId::DelaySync => file_names(DelaySync::ALL),
        _ => match id.spec().key {
            key if key.starts_with("mod") && key.ends_with("_source") => file_names(ModSource::ALL),
            key if key.starts_with("mod") && key.ends_with("_destination") => {
                file_names(ModDestination::ALL)
            }
            _ => Vec::new(),
        },
    }
}

fn line(spec: &ParamSpec, default: f32, in_patch: Option<f32>, names: &[String]) -> String {
    let kind = match spec.kind {
        ParamKind::Continuous(unit) => format!("{unit:?}"),
        ParamKind::Toggle => "Toggle".to_owned(),
        ParamKind::Choice { count, label } => {
            let choices: Vec<_> = (0..count)
                .map(|index| match names.get(index) {
                    Some(name) => format!("{}={name}", label(index)),
                    None => label(index).to_owned(),
                })
                .collect();
            format!("Choice[{}]", choices.join("|"))
        }
    };
    let mut line = format!(
        "{}\t{}\t{}\t{}\t{}..{}\tdefault {default}",
        spec.index.0, spec.key, spec.label, kind, spec.min, spec.max
    );
    if let Some(value) = in_patch {
        line.push_str(&format!("\tpatch {value}"));
    }
    line
}

/// What an engine starts with, in the order of [`GLOBAL_PARAMS`]: a test below
/// holds a new engine to these.
fn global_defaults() -> [GlobalParam; 2] {
    [
        GlobalParam::MasterVolume(1.0),
        GlobalParam::MidiClockMode(MidiClockMode::Off),
    ]
}

#[test]
fn an_engine_starts_with_the_frozen_global_defaults() {
    let play = |engine: &mut common::TestEngine| {
        engine.note_on(48, 0.8);
        common::render(engine, 0.1)
    };
    let patch = Patch::default();
    let mut new = common::engine(48_000.0, &patch);
    let mut set = common::engine(48_000.0, &patch);
    for default in global_defaults() {
        set.handle_control(default);
    }
    assert_eq!(play(&mut new), play(&mut set));

    // Off: a MIDI clock at another tempo is not followed.
    let tempo = new.tempo_bpm();
    for tick in 0..96 {
        new.midi_realtime(MidiRealtimeEvent::TimingClock {
            timestamp_micros: tick * 10_000,
        });
    }
    assert_eq!(new.tempo_bpm(), tempo);
}

fn param_list() -> String {
    let frozen = read(PATCH);
    let mut lines = vec![format!("schema_version {PATCH_SCHEMA_VERSION}")];
    for id in ParamId::ALL {
        lines.push(line(
            id.spec(),
            Patch::default().param(id),
            Some(frozen.param(id)),
            &choices_in_files(id),
        ));
    }
    assert_eq!(PARAMS.specs().len(), ParamId::ALL.len());
    lines.push("global".to_owned());
    let defaults = global_defaults();
    assert_eq!(defaults.len(), GLOBAL_PARAMS.specs().len());
    for (spec, default) in GLOBAL_PARAMS.specs().iter().zip(defaults) {
        let value = match default {
            GlobalParam::MasterVolume(volume) => volume,
            GlobalParam::MidiClockMode(mode) => mode.index() as f32,
        };
        lines.push(line(spec, value, None, &[]));
    }
    lines.join("\n") + "\n"
}

#[test]
fn the_parameters_are_those_that_were_frozen() {
    let now = param_list();
    for (now, frozen) in now.lines().zip(PARAM_LIST.lines()) {
        assert_eq!(now, frozen);
    }
    assert_eq!(now, PARAM_LIST);
}

#[test]
fn the_frozen_patch_loads_and_saves_unchanged() {
    let patch = read(PATCH);
    for id in ParamId::ALL {
        assert_ne!(patch.param(id), Patch::default().param(id), "{id:?}");
    }
    let saved = serde_json::to_string_pretty(&PatchFile::from(&patch)).unwrap();
    assert_eq!(saved, PATCH.trim_end());
}

/// A file from before a field existed, or from a later build that added one.
#[test]
fn a_file_may_miss_any_field_and_hold_more() {
    assert_eq!(read(r#"{"schema_version": 1}"#), Patch::default());
    let json = r#"{"schema_version": 1, "later": 3, "body": {"engine": "modal", "later": true}}"#;
    let mut expected = Patch::default();
    expected.body.engine = BodyEngine::Modal;
    assert_eq!(read(json), expected);
}
