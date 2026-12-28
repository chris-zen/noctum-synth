//! Bit-exact render checksums of every Rev2 factory program.
//!
//! Each program plays a held chord in its stored layer mode, with both
//! sequencer transports started, then releases half of it. The checksums are
//! in `tests/fixtures/render_golden/`; see `tests/support/golden.rs`.

#[path = "../support/executor.rs"]
mod executor;
#[path = "../support/golden.rs"]
mod golden;

use noctum_core::{VOICE_PACKS, dsp::FilterOversampling};
use noctum_hesper::instrument::{
    ControlMessage, GlobalParam, LayerId, LayerTarget, Program, SynthEngineWithMemory,
    TransportCommand,
    midi::{PROGRAM_DATA_SYSEX_LEN, decode},
};

use executor::{Executor, Renderer};
use golden::{Golden, RenderHash};

type Engine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 2>;

const FACTORY_SYSEX: &[u8] =
    include_bytes!("../../../reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx");
const PERIODS: [usize; 5] = [480, 33, 512, 7, 200];
const HELD_PERIODS: usize = 24;
const RELEASED_PERIODS: usize = 12;
const CHORD: [u8; 4] = [48, 55, 64, 72];

#[test]
fn factory_programs_render_unchanged_without_oversampling() {
    corpus(FilterOversampling::Off, "factory-off", Executor::Serial);
}

#[test]
fn factory_programs_render_unchanged_at_x4() {
    corpus(FilterOversampling::X4, "factory-x4", Executor::Serial);
}

/// The parallel executor's gate on the factory corpus, sequencers running:
/// 1 to 4 threads, segment caps from 32 to 512 frames, bit for bit the serial
/// checksums. Slow unoptimised: run with `--release`.
#[cfg(feature = "render-phases")]
#[test]
fn parallel_factory_programs_match_the_serial_goldens_without_oversampling() {
    if std::env::var_os(golden::BLESS_VAR).is_some() {
        return;
    }
    for exec in Executor::gate() {
        corpus(FilterOversampling::Off, "factory-off", exec);
    }
}

#[cfg(feature = "render-phases")]
#[test]
fn parallel_factory_programs_match_the_serial_goldens_at_x4() {
    if std::env::var_os(golden::BLESS_VAR).is_some() {
        return;
    }
    for exec in Executor::gate() {
        corpus(FilterOversampling::X4, "factory-x4", exec);
    }
}

fn corpus(oversampling: FilterOversampling, group: &'static str, exec: Executor) {
    let mut golden = Golden::new(group).labelled(exec.label());
    let mut engine =
        exec.wrap(Engine::new_with_effects_memory(48_000.0, vec![0.0; 48_000 * 4]).unwrap());
    for message in FACTORY_SYSEX.chunks_exact(PROGRAM_DATA_SYSEX_LEN) {
        let decoded = decode::program_data(message).unwrap();
        let hash = play(&mut engine, decoded.stored.into_program(), oversampling);
        golden.record(
            format!("bank{}-program{:03}", decoded.bank + 1, decoded.program),
            hash,
        );
    }
    golden.finish();
}

/// Plays one program on an engine that has played the ones before it, as a
/// user stepping through programs does.
fn play(
    engine: &mut Renderer<Engine>,
    program: Program,
    oversampling: FilterOversampling,
) -> RenderHash {
    let mut hash = RenderHash::new();
    engine.all_notes_off();
    engine.apply_patch_with_patterns(program.patch, Box::leak(Box::new(program.patterns)));
    engine.handle_control(GlobalParam::FilterOversampling(oversampling));
    let mut period = 0;
    for _ in 0..6 {
        render(engine, &mut period, &mut hash);
    }
    for layer in [LayerId::A, LayerId::B] {
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Explicit(layer.into()),
            command: TransportCommand::Start,
        });
    }
    for (index, note) in CHORD.iter().enumerate() {
        engine.note_on(*note, 0.55 + 0.1 * index as f32);
    }
    for _ in 0..HELD_PERIODS {
        render(engine, &mut period, &mut hash);
    }
    engine.note_off(CHORD[1]);
    engine.note_off(CHORD[3]);
    for _ in 0..RELEASED_PERIODS {
        render(engine, &mut period, &mut hash);
    }
    for layer in [LayerId::A, LayerId::B] {
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Explicit(layer.into()),
            command: TransportCommand::Stop,
        });
    }
    hash
}

fn render(engine: &mut Renderer<Engine>, period: &mut usize, hash: &mut RenderHash) {
    let mut buffer = vec![0.0f32; PERIODS[*period % PERIODS.len()] * 2];
    *period += 1;
    engine.process_interleaved(&mut buffer, 2);
    hash.add(&buffer);
}
