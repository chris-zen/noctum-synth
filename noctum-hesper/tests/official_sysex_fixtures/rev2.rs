//! Official Sequential Rev2 factory-bank regressions.

use noctum_core::VOICE_PACKS;
use noctum_hesper::instrument::{
    ControlMessage, EffectType, LayerId, LayerMode, LayerTarget, ModDestination, PanModMode,
    PolyVelocity, StoredProgram, SynthEngineWithMemory, TransportCommand,
    midi::{
        PROGRAM_DATA_LEN, PROGRAM_DATA_SYSEX_LEN, PROGRAM_EDIT_BUFFER_SYSEX_LEN,
        PROGRAM_PACKED_LEN, decode, encode,
    },
    units::unpack_program_data,
};

const FACTORY_SYSEX: &[u8] =
    include_bytes!("../../../reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx");

#[test]
fn official_factory_bank_has_the_verified_layer_mode_distribution() {
    let mut counts = [0_usize; 3];

    for message in FACTORY_SYSEX.chunks_exact(PROGRAM_DATA_SYSEX_LEN) {
        let decoded = decode::program_data(message).unwrap();
        let index = match decoded.stored.mode {
            LayerMode::Normal => 0,
            LayerMode::Stack => 1,
            LayerMode::Split => 2,
        };
        counts[index] += 1;
    }

    assert_eq!(counts, [174, 266, 72]);
}

#[test]
fn official_factory_bank_decodes_two_finite_layers() {
    assert_eq!(FACTORY_SYSEX.len() / PROGRAM_DATA_SYSEX_LEN, 512);
    for (index, message) in FACTORY_SYSEX
        .chunks_exact(PROGRAM_DATA_SYSEX_LEN)
        .enumerate()
    {
        let patch = decode::program_data(message).unwrap().stored;
        for layer in [LayerId::A, LayerId::B] {
            patch.layer(layer).for_each_param(|param, value| {
                assert!(value.is_finite(), "program {index} {layer:?} {param:?}");
            });
            patch.layer(layer).for_each_modulation(|route, slot| {
                assert!(
                    slot.amount.is_finite(),
                    "program {index} {layer:?} {route:?}"
                );
            });
        }
    }
}

#[test]
fn documented_factory_regressions_preserve_layer_b_identity() {
    let cases = [
        (
            1,
            "All That Glitter",
            "All That Glitter B",
            24.0,
            74.0 / 127.0,
        ),
        (5, "BoiteMusique", "BoiteMusique", 62.0, 0.0),
        (18, "Horn Busker", "League Brass", 24.0, 37.0 / 127.0),
        (37, "Sitcom Piano", "Sitcom Pad", 43.0, 90.0 / 127.0),
    ];
    for (program, name_a, name_b, osc1_frequency_b, resonance_b) in cases {
        let patch = decode::program_data(factory_message(program))
            .unwrap()
            .stored;
        assert_eq!(patch.layer_a.name.as_str(), name_a);
        assert_eq!(patch.layer_b.name.as_str(), name_b);
        assert_eq!(patch.layer_b.osc1.frequency, osc1_frequency_b);
        assert!((patch.layer_b.filter.resonance - resonance_b).abs() < 0.001);
    }
}

#[test]
fn factory_effect_types_match_the_program_names() {
    let cases = [
        (23, LayerId::B, "Intellect Ring", EffectType::RingMod),
        (95, LayerId::A, "FierceFlangePad", EffectType::Flanger1),
        (463, LayerId::A, "DCO Chorus", EffectType::Chorus),
        (483, LayerId::A, "Vibe Verb", EffectType::Reverb),
    ];
    for (program, layer, name, effect) in cases {
        let patch = decode::program_data(factory_message(program))
            .unwrap()
            .stored;
        let layer = patch.layer(layer);
        assert_eq!(layer.name.as_str(), name);
        assert!(layer.effects.enabled, "{name}");
        assert_eq!(layer.effects.effect_type, effect, "{name}");
    }
}

#[test]
fn documented_factory_layer_programs_render_without_parameter_workarounds() {
    for program in [1, 5, 18, 37] {
        let patch = decode::program_data(factory_message(program))
            .unwrap()
            .stored;
        let effects_memory = vec![0.0; 48_000 * 4].into_boxed_slice();
        let mut engine = SynthEngineWithMemory::<_, VOICE_PACKS, 2>::new_with_effects_memory(
            48_000.0,
            effects_memory,
        )
        .unwrap();
        engine.apply_patch(&patch);
        engine.note_on(60, 1.0);

        let mut output = vec![0.0; 48_000 * 2];
        engine.process(&mut output);
        let mean_square = output
            .iter()
            .skip(8_192)
            .map(|sample| sample * sample)
            .sum::<f32>()
            / (output.len() - 8_192) as f32;
        let rms = mean_square.sqrt();
        assert!(
            rms > 0.000_01,
            "factory program {program} should render without changing cutoff or envelope amount; RMS {rms}"
        );
    }
}

#[test]
fn f1_001_poly_sequence_plays_every_note_of_its_first_step() {
    let patch = decode::program_data(factory_message(0)).unwrap().stored;
    assert_eq!(patch.layer_a.name.as_str(), "LosVangelis2041");
    let steps = &patch.sequences.layer_a.poly.steps;
    assert_eq!(
        [0, 1, 2].map(|lane| steps[0].lanes[lane].velocity),
        [105, 91, 98].map(PolyVelocity::Velocity)
    );
    assert_eq!(steps.iter().position(|step| step.is_reset()), Some(24));

    let mut engine = engine_playing(patch, &[LayerId::A]);
    engine.process(&mut [0.0; 2]);
    assert_eq!(engine.layer_active_voice_count(LayerId::A), 3);
}

#[test]
fn f1_002_stack_sequences_play_on_both_layers() {
    let patch = decode::program_data(factory_message(1)).unwrap().stored;
    assert_eq!(patch.mode, LayerMode::Stack);
    assert_eq!(patch.layer_a.name.as_str(), "All That Glitter");
    assert_eq!(patch.layer_b.name.as_str(), "All That Glitter B");

    let mut engine = engine_playing(patch, &[LayerId::A, LayerId::B]);
    engine.process(&mut [0.0; 2]);
    assert_eq!(engine.layer_active_voice_count(LayerId::A), 2);
    assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);
}

#[test]
fn chord_stab_maj7_sequence_plays_all_32_steps_as_major_seventh_chords() {
    const ROOTS: [u8; 8] = [60, 63, 65, 67, 60, 63, 58, 60];
    let patch = decode::program_data(factory_message(323)).unwrap().stored;
    assert_eq!(patch.layer_a.name.as_str(), "Chord Stab Maj7");
    let steps = &patch.sequences.layer_a.poly.steps;
    assert_eq!(steps.iter().position(|step| step.is_reset()), Some(32));

    let mut engine = engine_playing(patch, &[LayerId::A]);
    let mut played = 0;
    let mut previous = None;
    // Ten milliseconds per block, so every step is observed after its attack.
    let mut block = [0.0; 960];
    while played <= 32 {
        engine.process(&mut block);
        let step = engine.pattern_position(LayerId::A).unwrap().steps[0];
        if step == previous {
            continue;
        }
        previous = step;
        engine.process(&mut block);
        let step = usize::from(step.unwrap());
        assert_eq!(step, played % 32);
        let root = ROOTS[step / 4];
        let notes = engine.active_notes();
        for note in [0, 4, 7, 11].map(|interval| root + interval) {
            assert!(notes.contains(&note), "step {step} is missing {note}");
        }
        played += 1;
    }
}

#[test]
fn factory_bank_tempo_bytes_stay_in_their_documented_ranges() {
    let mut raw = [0_u8; PROGRAM_DATA_LEN];
    for message in FACTORY_SYSEX.as_chunks::<PROGRAM_DATA_SYSEX_LEN>().0 {
        unpack_program_data(&message[6..6 + PROGRAM_PACKED_LEN], &mut raw);
        for layer_offset in [0, 1024] {
            assert!((30..=250).contains(&raw[layer_offset + 130]), "BPM");
            assert!(raw[layer_offset + 131] <= 12, "clock divide");
        }
    }
}

#[test]
fn f1_004_gated_sequence_advances_while_a_key_is_held() {
    let patch = decode::program_data(factory_message(3)).unwrap().stored;
    assert_eq!(patch.layer_a.name.as_str(), "Balalaika2017");

    let effects_memory = vec![0.0; 48_000 * 4].into_boxed_slice();
    let mut engine = SynthEngineWithMemory::<_, VOICE_PACKS, 2>::new_with_effects_memory(
        48_000.0,
        effects_memory,
    )
    .unwrap();
    let program = patch.into_program();
    engine.apply_patch_with_patterns(program.patch, Box::leak(Box::new(program.patterns)));
    engine.note_on(60, 1.0);

    let mut output = vec![0.0; 48_000 * 2];
    engine.process(&mut output);
    assert!(
        engine.pattern_position(LayerId::A).is_some()
            || engine.pattern_position(LayerId::B).is_some(),
        "F1-004 gated sequence should advance while a key is held"
    );
    let rms =
        (output.iter().map(|sample| sample * sample).sum::<f32>() / output.len() as f32).sqrt();
    assert!(rms > 0.000_01, "F1-004 should produce audio; rms={rms}");
}

#[test]
fn factory_decode_encode_decode_preserves_both_layers_and_mode() {
    for program in [1, 5, 18, 37] {
        let source = decode::program_data(factory_message(program))
            .unwrap()
            .stored;
        let mut message = [0_u8; PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        encode::program_edit_buffer(&source, &mut message).unwrap();
        let decoded = decode::program_edit_buffer(&message).unwrap();

        assert_eq!(decoded.mode, source.mode, "program {program}");
        assert_eq!(decoded.split_point, source.split_point, "program {program}");
        for layer in [LayerId::A, LayerId::B] {
            let expected = source.layer(layer);
            let actual = decoded.layer(layer);
            assert_eq!(actual.name, expected.name, "program {program} {layer:?}");
            assert_eq!(
                actual.osc1.frequency, expected.osc1.frequency,
                "program {program} {layer:?}"
            );
            assert!(
                (actual.filter.cutoff - expected.filter.cutoff).abs() < 0.05,
                "program {program} {layer:?}"
            );
            assert!(
                (actual.filter.resonance - expected.filter.resonance).abs() < 0.001,
                "program {program} {layer:?}"
            );
        }
    }
}

#[test]
fn factory_chord_programs_decode_the_chords_their_names_describe() {
    let cases: [(usize, LayerId, &[u8]); 3] = [
        (100, LayerId::B, &[0, 3, 7]),     // Dub Chord (minor)
        (323, LayerId::A, &[0, 4, 7, 11]), // Chord Stab Maj7
        (458, LayerId::B, &[0, 4, 7]),     // Clean Club Major
    ];
    for (program, layer, intervals) in cases {
        let decoded = decode::program_data(factory_message(program)).unwrap();
        assert_eq!(
            decoded.stored.layer(layer).unison_chord.intervals(),
            intervals,
            "program {program} {layer:?}"
        );
    }
}

#[test]
fn factory_chords_pan_modes_and_sequences_survive_a_round_trip() {
    let (mut chords, mut fixed_pans) = (0, 0);
    for message in FACTORY_SYSEX.as_chunks::<PROGRAM_DATA_SYSEX_LEN>().0 {
        let imported = decode::program_data(message).unwrap();
        let mut rebuilt = [0_u8; PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(
            imported.bank,
            imported.program,
            &imported.stored,
            &mut rebuilt,
        )
        .unwrap();
        let decoded = decode::program_data(&rebuilt).unwrap();
        for layer in [LayerId::A, LayerId::B] {
            let expected = imported.stored.layer(layer);
            let actual = decoded.stored.layer(layer);
            assert_eq!(actual.unison_chord, expected.unison_chord);
            assert_eq!(
                decoded.stored.sequences.layer(layer),
                imported.stored.sequences.layer(layer)
            );
            assert_eq!(
                actual.amplifier.pan_mod_mode,
                expected.amplifier.pan_mod_mode
            );
            chords += usize::from(!expected.unison_chord.is_empty());
            fixed_pans += usize::from(expected.amplifier.pan_mod_mode == PanModMode::Fixed);
        }
    }
    assert_eq!((chords, fixed_pans), (53, 132));
}

#[test]
fn factory_sequences_become_patterns_that_go_back_to_a_rev2() {
    for message in FACTORY_SYSEX.as_chunks::<PROGRAM_DATA_SYSEX_LEN>().0 {
        let imported = decode::program_data(message).unwrap();
        let program = imported.stored.into_program();
        let (stored, misfits) = program.to_stored();
        let name = format!("bank {} program {}", imported.bank, imported.program);
        assert_eq!(misfits, [None; 2], "{name}");
        // A rest that keeps a value is written as that value, so compare what
        // a second conversion gives.
        let again = stored.clone().into_program().to_stored().0;
        assert_eq!(again.sequences, stored.sequences, "{name}");
    }
}

#[test]
fn factory_program_decodes_mod_destination_indices() {
    let message = &FACTORY_SYSEX[..PROGRAM_DATA_SYSEX_LEN];
    let decoded = decode::program_data(message).unwrap();
    assert_eq!(
        decoded.stored.layer_a.lfos[2].destination,
        ModDestination::Osc1ShapeMod
    );

    let mut raw = [0_u8; PROGRAM_DATA_LEN];
    unpack_program_data(&message[6..6 + PROGRAM_PACKED_LEN], &mut raw);
    assert_eq!(raw[67] & 0x7f, 7);
    assert_eq!(raw[93] & 0x7f, 3);
}

fn engine_playing(
    stored: StoredProgram,
    layers: &[LayerId],
) -> SynthEngineWithMemory<Box<[f32]>, VOICE_PACKS, 2> {
    let effects_memory = vec![0.0; 48_000 * 4].into_boxed_slice();
    let mut engine = SynthEngineWithMemory::<_, VOICE_PACKS, 2>::new_with_effects_memory(
        48_000.0,
        effects_memory,
    )
    .unwrap();
    let program = stored.into_program();
    engine.apply_patch_with_patterns(program.patch, Box::leak(Box::new(program.patterns)));
    for layer in layers {
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Explicit((*layer).into()),
            command: TransportCommand::Start,
        });
    }
    engine
}

fn factory_message(program: usize) -> &'static [u8] {
    let offset = program * PROGRAM_DATA_SYSEX_LEN;
    &FACTORY_SYSEX[offset..offset + PROGRAM_DATA_SYSEX_LEN]
}
