//! The frozen parameter list and patch format of version 1: see "Frozen format"
//! in the crate's README.
//!
//! `golden/params-v1.txt` is the list of the parameters, one a line, and
//! `golden/patch-v1.selkie` a patch file with no value left at its default. A
//! failure here means that a saved patch, a controller map or a host would break.
//! Only a new parameter or a new choice at the end of its list may change these
//! files, by new lines and new ends of lines.

#![cfg(feature = "json")]

mod common;

use noctum_core::{
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    param::{ParamKind, ParamSpec},
};
use noctum_selkie::{
    GLOBAL_PARAMS, GlobalParam, Multi, PARAMS, ParamId, Patch, ResonatorEngine, preset::json,
};

const PARAM_LIST: &str = include_str!("golden/params-v1.txt");
const PATCH: &str = include_str!("golden/patch-v1.selkie");

fn read(text: &str) -> Multi {
    let file = serde_json::from_str(text).expect("a patch file");
    let (setup, _, omissions) = json::from_file(file).expect("a program");
    assert!(!omissions.any());
    setup
}

fn patch_of(text: &str) -> Patch {
    read(text).layer(0).program.patch
}

fn line(spec: &ParamSpec, default: f32, in_patch: Option<f32>) -> String {
    let kind = match spec.kind {
        ParamKind::Continuous(unit) => format!("{unit:?}"),
        ParamKind::Toggle => "Toggle".to_owned(),
        ParamKind::Choice { count, label } => {
            let choices: Vec<_> = (0..count).map(label).collect();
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
    let frozen = patch_of(PATCH);
    let mut lines = Vec::new();
    for id in ParamId::ALL {
        lines.push(line(
            id.spec(),
            Patch::default().param(id),
            Some(frozen.param(id)),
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
        lines.push(line(spec, value, None));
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
    let setup = read(PATCH);
    for id in ParamId::ALL {
        let value = setup.layer(0).program.patch.param(id);
        assert_ne!(value, Patch::default().param(id), "{id:?}");
    }
    let saved = serde_json::to_string_pretty(&json::to_file(&setup, "")).unwrap();
    assert_eq!(saved, PATCH.trim_end());
}

/// A file from before a parameter existed.
#[test]
fn a_file_may_miss_any_parameter() {
    let file = r#"{"format": "noctum.program", "version": 1, "instrument": "selkie",
        "revision": 1, "layers": [{"params": {"resonator_engine": "Modal"}}]}"#;
    let mut expected = Patch::default();
    expected.resonator.engine = ResonatorEngine::Modal;
    assert_eq!(patch_of(file), expected);
}
