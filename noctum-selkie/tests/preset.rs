//! Programs in the Noctum preset format.
//!
//! `golden/program-v1.nctm` pins the bytes of one factory program. It may
//! change only while no program has been saved in the format.

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

use noctum_protocol::format::{Error, Omissions};
use noctum_selkie::{FACTORY_PATCHES, Multi, ParamId, preset};

const GOLDEN: &[u8] = include_bytes!("golden/program-v1.nctm");

fn encode(setup: &Multi, name: &str) -> Vec<u8> {
    let mut bytes = heapless::Vec::<u8, 65536>::new();
    preset::write(setup, name, &mut bytes).unwrap();
    bytes.to_vec()
}

fn assert_round_trip(setup: &Multi, name: &str) {
    let (read, read_name, omissions) = preset::read(&encode(setup, name)).unwrap();
    assert_eq!(&read, setup);
    assert_eq!(read_name, name);
    assert_eq!(omissions, Omissions::default());
    #[cfg(feature = "json")]
    {
        let text = serde_json::to_string_pretty(&preset::json::to_file(setup, name)).unwrap();
        let file = serde_json::from_str(&text).unwrap();
        let (read, read_name, omissions) = preset::json::from_file(file).unwrap();
        assert_eq!(omissions, Omissions::default(), "{text}");
        assert_eq!(&read, setup, "{text}");
        assert_eq!(read_name, name);
    }
}

#[test]
fn every_factory_program_comes_back() {
    for factory in &FACTORY_PATCHES {
        assert_round_trip(&Multi::from(factory.program()), factory.name());
    }
}

#[test]
fn four_timbres_with_zones_come_back() {
    let mut setup = Multi::default();
    setup.set_count(4);
    for (index, factory) in FACTORY_PATCHES.iter().take(4).enumerate() {
        let layer = setup.layer_mut(index);
        layer.program = factory.program();
        layer.zone.low = index as u8 * 24;
        layer.zone.high = index as u8 * 24 + 23;
        layer.zone.channel = index as u8 + 1;
        layer.zone.level = 0.25 * (index + 1) as f32;
        layer.zone.pan = -0.5 + 0.25 * index as f32;
        layer.zone.transpose = -12 * index as i8;
    }
    setup.share_tempo(0);
    assert_round_trip(&setup, "Four");
}

#[test]
fn the_bytes_are_those_that_were_frozen() {
    let factory = &FACTORY_PATCHES[0];
    let setup = Multi::from(factory.program());
    assert_eq!(encode(&setup, factory.name()), GOLDEN);
}

/// A number that a row has for its target never changes.
#[test]
fn the_targets_of_pattern_rows_are_the_numbers_of_their_parameters() {
    let numbers: Vec<_> = noctum_selkie::PATTERN_TARGETS
        .iter()
        .map(|&id| noctum_selkie::pattern_target_index(id).0)
        .collect();
    let expected: Vec<_> = noctum_selkie::PATTERN_TARGETS
        .iter()
        .map(|&id| ParamId::ALL.iter().position(|&other| other == id).unwrap() as u8)
        .collect();
    assert_eq!(numbers, expected);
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

/// Records are decoded as they arrive, before the CRC, so damaged ones are.
#[test]
fn damaged_records_never_panic() {
    let bytes = encode(&Multi::from(FACTORY_PATCHES[1].program()), "Damaged");
    let mut state = 0x1234_5678_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for _ in 0..20_000 {
        let mut bad = bytes.clone();
        for _ in 0..=random(4) {
            let at = random(bad.len());
            bad[at] = random(256) as u8;
        }
        bad.truncate(random(bad.len()) + 1);
        let _ = preset::read(&bad);
    }
}
