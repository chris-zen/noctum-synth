//! Programs in the Noctum preset format.
//!
//! `golden/program-v1.nctm` pins the bytes of one program. It may change only
//! while no program has been saved in the format.

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

use noctum_core::VOICE_PACKS;
use noctum_core::sequencer::{
    NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternBank, PatternName, PatternRow,
    Percent, RowKind, RowSettings, StepLength, StepOffset,
};
use noctum_hesper::instrument::{
    ChordMemory, LayerId, LayerMode, ModDestination, ModSource, PARAM_POSITIONS, Patch,
    ProgramPatterns, SynthWithMemory, preset,
};
#[cfg(feature = "json")]
use noctum_hesper::instrument::{Program, preset::json};
use noctum_protocol::format::{Error, Omissions};
use rand_core::{Rng, SeedableRng};
use rand_pcg::Pcg32;

const GOLDEN: &[u8] = include_bytes!("golden/program-v1.nctm");

fn encode(patch: &Patch, patterns: &ProgramPatterns) -> Vec<u8> {
    let mut bytes = heapless::Vec::<u8, 65536>::new();
    preset::write(patch, patterns, &mut bytes).unwrap();
    bytes.to_vec()
}

fn decode(bytes: &[u8]) -> Result<(Patch, ProgramPatterns, Omissions), Error> {
    let mut patch = Patch::default();
    let mut patterns = ProgramPatterns::default();
    let omissions = preset::read(bytes, &mut patch, &mut patterns)?;
    Ok((patch, patterns, omissions))
}

fn assert_round_trip(patch: &Patch, patterns: &ProgramPatterns) {
    let (decoded, decoded_patterns, omissions) = decode(&encode(patch, patterns)).unwrap();
    assert_eq!(format!("{decoded:?}"), format!("{patch:?}"));
    assert_eq!(&decoded_patterns, patterns);
    assert_eq!(omissions, Omissions::default());
}

fn unit(rng: &mut impl Rng) -> f32 {
    rng.next_u32() as f32 / u32::MAX as f32
}

fn random_bank(rng: &mut impl Rng) -> PatternBank {
    let mut note_row = PatternRow::new(RowSettings {
        step_count: 96,
        ..RowSettings::for_note(48)
    });
    for step in note_row.note_steps_mut() {
        if rng.next_u32().is_multiple_of(3) {
            *step = NoteStep {
                on: true,
                slide: rng.next_u32().is_multiple_of(2),
                velocity: (rng.next_u32() % 127) as u8 + 1,
                pitch: ((rng.next_u32() % 129) as i16 - 64) as i8,
                length: StepLength::from_steps(unit(rng) * 8.0 + 0.1),
                offset: StepOffset::from_percent(unit(rng) * 80.0 - 40.0),
                repeats: (rng.next_u32() % 8) as u8 + 1,
                ramp: ((rng.next_u32() % 201) as i16 - 100) as i8,
                chance: (rng.next_u32() % 101) as u8,
            };
        }
    }
    let mut param_row = PatternRow::new(RowSettings {
        kind: RowKind::Param(ParamSettings {
            target: ParamTarget::Destination(noctum_core::control::ModDestinationIndex(10)),
            amount: Percent::from_percent(unit(rng) * 200.0 - 100.0),
            glide: Percent::from_percent(unit(rng) * 100.0),
        }),
        ..RowSettings::default()
    });
    for step in param_row.param_steps_mut().iter_mut().take(20) {
        *step = ParamStep {
            on: rng.next_u32().is_multiple_of(2),
            glide: rng.next_u32().is_multiple_of(2),
            value: Percent::from_percent(unit(rng) * 200.0 - 100.0),
            chance: (rng.next_u32() % 101) as u8,
        };
    }
    let mut pattern = Pattern::default();
    pattern.name = PatternName::new("Line");
    pattern.rows.push(note_row).unwrap();
    pattern.rows.push(param_row).unwrap();
    PatternBank::from_patterns([Pattern::default(), pattern], 1)
}

fn random_program(seed: u64) -> (Patch, ProgramPatterns) {
    let mut rng = Pcg32::seed_from_u64(seed);
    let mut patch = Patch::default();
    patch.mode = [LayerMode::Normal, LayerMode::Stack, LayerMode::Split][seed as usize % 3];
    patch.set_split_point(if seed.is_multiple_of(7) {
        0
    } else {
        (rng.next_u32() % 121) as u8
    });
    for id in [LayerId::A, LayerId::B] {
        let layer = patch.layer_mut(id);
        for param in PARAM_POSITIONS {
            let spec = param.spec();
            layer.set_param(param, spec.min + unit(&mut rng) * (spec.max - spec.min));
        }
        layer.program_volume = unit(&mut rng);
        layer.pan = unit(&mut rng) * 2.0 - 1.0;
        layer.transpose = ((rng.next_u32() % 49) as i16 - 24) as i8;
        for slot in &mut layer.mod_matrix.free_slots {
            slot.enabled = rng.next_u32().is_multiple_of(2);
            slot.source = ModSource::ALL[rng.next_u32() as usize % ModSource::ALL.len()];
            slot.destination =
                ModDestination::ALL[rng.next_u32() as usize % ModDestination::ALL.len()];
            slot.amount = unit(&mut rng) * 2.0 - 1.0;
        }
        layer.mod_matrix.dedicated[1].amount = unit(&mut rng);
        layer.unison_chord = ChordMemory::from_intervals(&[0, 4, 7]);
        layer.name.push_str("Random").unwrap();
    }
    let patterns = ProgramPatterns {
        layer_a: random_bank(&mut rng),
        layer_b: PatternBank::default(),
    };
    (patch, patterns)
}

#[test]
fn the_init_program_comes_back() {
    assert_round_trip(&Patch::default(), &ProgramPatterns::default());
}

#[test]
fn random_programs_come_back() {
    for seed in 0..60 {
        let (patch, patterns) = random_program(seed);
        assert_round_trip(&patch, &patterns);
    }
}

#[test]
fn the_bytes_are_those_that_were_frozen() {
    let (patch, patterns) = random_program(1);
    assert_eq!(encode(&patch, &patterns), GOLDEN);
}

#[test]
fn a_program_that_is_not_whole_is_refused() {
    let (patch, patterns) = random_program(3);
    let bytes = encode(&patch, &patterns);
    for length in [0, 3, 6, 40, bytes.len() - 1] {
        assert!(decode(&bytes[..length]).is_err(), "{length}");
    }
    let mut changed = bytes.clone();
    let middle = changed.len() / 2;
    changed[middle] ^= 1;
    assert!(decode(&changed).is_err());
}

/// Records are decoded as they arrive, before the CRC, so damaged ones are.
#[test]
fn damaged_records_never_panic() {
    let (patch, patterns) = random_program(4);
    let bytes = encode(&patch, &patterns);
    let mut rng = Pcg32::seed_from_u64(99);
    for _ in 0..20_000 {
        let mut bad = bytes.clone();
        for _ in 0..=rng.next_u32() % 4 {
            let at = rng.next_u32() as usize % bad.len();
            bad[at] = rng.next_u32() as u8;
        }
        bad.truncate(rng.next_u32() as usize % bad.len() + 1);
        let _ = decode(&bad);
    }
}

#[test]
fn a_panned_layer_is_quieter_on_the_other_side() {
    let peaks = |pan: f32| {
        let mut engine = SynthWithMemory::<Vec<f32>, VOICE_PACKS, 1, Box<ProgramPatterns>>::new_with_effects_memory(48_000.0, vec![0.0; 9_600]).unwrap();
        let mut patch = Patch::default();
        patch.layer_a.pan = pan;
        engine.apply_patch(&patch);
        engine.note_on(60, 1.0);
        let mut buffer = vec![0.0; 2 * 4800];
        engine.process_interleaved(&mut buffer, 2);
        let peak = |side: usize| {
            buffer
                .iter()
                .skip(side)
                .step_by(2)
                .fold(0.0_f32, |peak, sample| peak.max(f32::abs(*sample)))
        };
        (peak(0), peak(1))
    };
    let (left, right) = peaks(1.0);
    assert!(left < 1e-6 && right > 0.01, "{left} {right}");
    let (left, right) = peaks(-1.0);
    assert!(right < 1e-6 && left > 0.01, "{left} {right}");
}

#[cfg(feature = "json")]
#[test]
fn programs_come_back_from_json() {
    let programs = (0..60).map(random_program).chain([Default::default()]);
    for (patch, patterns) in programs {
        let program = Program { patch, patterns };
        let text = serde_json::to_string_pretty(&json::to_file(&program)).unwrap();
        let (read, omissions) = json::from_file(serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(omissions, Omissions::default(), "{text}");
        assert_eq!(format!("{:?}", read.patch), format!("{:?}", program.patch));
        assert_eq!(read.patterns, program.patterns);
    }
}
