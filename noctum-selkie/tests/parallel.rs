//! The voices shared out over threads sound the same, bit for bit, as on one.

use noctum_core::{
    control::{ControlMessage, LayerTarget, TransportCommand},
    sequencer::PatternBank,
};
use noctum_parallel::{ParallelEngine, PoolConfig};
use noctum_selkie::{FACTORY_PATCHES, ParamId, Patch, SynthEngine, VOICES, delay_memory_len};

const SAMPLE_RATE: f32 = 48_000.0;
/// Host buffers of the sizes a callback may ask for, in frames: within a
/// segment, a whole one, and more than one.
const BUFFERS: [usize; 6] = [1, 37, 256, 512, 5, 1023];

type Engine = SynthEngine<Vec<f32>, Box<PatternBank>>;

fn engine(patch: &Patch) -> Engine {
    let memory = vec![0.0; delay_memory_len(SAMPLE_RATE)];
    let mut engine = Engine::with_patterns(SAMPLE_RATE, memory).unwrap();
    engine.apply_patch(patch);
    engine
}

/// The factory patches with every voice in use, in turn spread in Poly and
/// stacked in Mono, and every effect on.
fn sounds() -> impl Iterator<Item = Patch> {
    FACTORY_PATCHES.iter().enumerate().map(|(index, factory)| {
        let mut patch = factory.patch;
        patch.set_param(ParamId::VoiceSpread, 0.7);
        patch.set_param(ParamId::DelayMix, 0.3);
        patch.set_param(ParamId::ReverbMix, 0.3);
        if index % 2 == 0 {
            patch.set_param(ParamId::PlayMode, 1.0);
        } else {
            let unison = VOICES.min(ParamId::UnisonVoices.spec().max as usize + 1);
            patch.set_param(ParamId::UnisonVoices, (unison - 1) as f32);
        }
        patch
    })
}

/// Plays chords that come and go while others still ring, then the factory
/// sequence of the sound, with `render` asked for buffers of many sizes.
fn play<E>(
    engine: &mut E,
    index: usize,
    control: fn(&mut E) -> &mut Engine,
    render: fn(&mut E, &mut [f32]),
) -> Vec<u32> {
    let mut output = Vec::new();
    let mut run = |engine: &mut E, buffers: usize| {
        for &frames in BUFFERS.iter().cycle().take(buffers) {
            let mut buffer = vec![0.0; 2 * frames];
            render(engine, &mut buffer);
            output.extend(buffer.iter().map(|sample| sample.to_bits()));
        }
    };
    for chord in 0..4u8 {
        for note in 0..VOICES as u8 / 2 {
            control(engine).note_on(36 + 5 * chord + 3 * note, 0.8);
        }
        run(engine, 6);
        for note in 0..VOICES as u8 / 2 {
            control(engine).note_off(36 + 5 * chord + 3 * note);
        }
        run(engine, 3);
    }
    let factory = &FACTORY_PATCHES[index];
    control(engine).set_patterns(Some(Box::new(factory.program().patterns)));
    control(engine).handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command: TransportCommand::Start,
    });
    control(engine).note_on(48, 0.9);
    run(engine, 60);
    output
}

#[test]
fn every_thread_count_renders_the_same_samples() {
    for (index, patch) in sounds().enumerate() {
        let mut serial = engine(&patch);
        let expected = play(
            &mut serial,
            index,
            |engine| engine,
            |engine, buffer| engine.process_interleaved(buffer, 2),
        );
        assert!(expected.iter().any(|&bits| f32::from_bits(bits) != 0.0));
        for threads in [2, 4] {
            let config = PoolConfig::with_threads(threads);
            let mut parallel = ParallelEngine::new(engine(&patch), &config).unwrap();
            let got = play(
                &mut parallel,
                index,
                |parallel| parallel,
                |parallel, buffer| parallel.process_interleaved(buffer, 2),
            );
            assert!(expected == got, "sound {index} on {threads} threads");
            if VOICES > 1 {
                let workers: u64 = (1..threads).map(|t| parallel.pool().times(t).busy_ns).sum();
                assert!(workers > 0, "sound {index}: the workers did nothing");
            }
        }
    }
}
