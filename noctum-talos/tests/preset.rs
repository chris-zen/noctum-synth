//! Programs in the Noctum preset format.
//!
//! `golden/params-v1.txt` lists where each parameter is in a record, and
//! `golden/program-v1.nctm` pins the bytes of one factory kit. They may change
//! only while no program has been saved in the format.

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

use noctum_core::sequencer::{KeySettings, RunMode};
use noctum_protocol::format::{Error, Omissions};
use noctum_talos::{
    FACTORY_KITS, KitParam, Model, ParamId, Program, VoiceParam,
    preset::{self, MIX, SOUND},
};

const PARAMS: &str = include_str!("golden/params-v1.txt");
const GOLDEN: &[u8] = include_bytes!("golden/program-v1.nctm");

fn encode(program: &Program, name: &str) -> Vec<u8> {
    let mut bytes = heapless::Vec::<u8, 65536>::new();
    preset::write(program, name, &mut bytes).unwrap();
    bytes.to_vec()
}

fn assert_round_trip(program: &Program, name: &str) {
    let (read, read_name, omissions) = preset::read(&encode(program, name)).unwrap();
    assert_eq!(&read, program);
    assert_eq!(read_name, name);
    assert_eq!(omissions, Omissions::default());
    #[cfg(feature = "json")]
    {
        let text = serde_json::to_string_pretty(&preset::json::to_file(program, name)).unwrap();
        let file = serde_json::from_str(&text).unwrap();
        let (read, read_name, omissions) = preset::json::from_file(file).unwrap();
        assert_eq!(omissions, Omissions::default(), "{text}");
        assert_eq!(&read, program, "{text}");
        assert_eq!(read_name, name);
    }
}

#[test]
fn every_factory_kit_comes_back() {
    for factory in &FACTORY_KITS {
        assert_round_trip(&factory.program(), factory.name);
    }
}

#[test]
fn every_parameter_comes_back_at_both_ends() {
    for model in Model::ALL {
        for top in [false, true] {
            let mut program = Program::default();
            for id in ParamId::all() {
                let spec = id.spec();
                let value = match id {
                    ParamId::Voice(_, VoiceParam::Model) => model as u8 as f32,
                    _ if top => spec.max,
                    _ => spec.min,
                };
                program.kit.set_param(id, value);
            }
            assert_round_trip(&program, "Ends");
        }
    }
}

#[test]
fn parameters_keep_their_places() {
    let line = |place: String, id: ParamId| {
        let spec = id.spec();
        let choices: Vec<_> = (0..=spec.max as usize)
            .filter_map(|index| spec.choice_label(index))
            .collect();
        let line = format!(
            "{place} {} {} {} {}",
            spec.key,
            spec.min,
            spec.max,
            choices.join("|")
        );
        format!("{}\n", line.trim_end())
    };
    let mut list = String::new();
    for (name, params) in [("sound", &SOUND[..]), ("mix", &MIX[..])] {
        for (place, &param) in params.iter().enumerate() {
            list += &line(format!("{name} {place}"), ParamId::Voice(0, param));
        }
    }
    for (place, param) in KitParam::ALL.into_iter().enumerate() {
        list += &line(format!("kit {place}"), ParamId::Kit(param));
    }
    assert_eq!(list, PARAMS);
}

#[test]
fn the_bytes_are_those_that_were_frozen() {
    let factory = &FACTORY_KITS[0];
    assert_eq!(encode(&factory.program(), factory.name), GOLDEN);
}

/// Keys play drums here, so a pattern that waits for them would never play.
#[test]
fn a_program_is_read_free_from_keys() {
    let mut program = Program::default();
    program.patterns.selected_mut().keys.run = RunMode::KeyStep;
    let (read, _, _) = preset::read(&encode(&program, "")).unwrap();
    assert_eq!(read.patterns.selected().keys, KeySettings::default());
}

#[test]
fn another_instruments_program_is_refused() {
    let mut bytes = heapless::Vec::<u8, 256>::new();
    let mut header = noctum_protocol::format::Header::default();
    header.r#instrument = noctum_protocol::format::instrument::HESPER;
    noctum_protocol::format::Writer::new(&mut bytes, &header)
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(preset::read(&bytes).unwrap_err(), Error::Instrument);
}
