//! The sequences that come with the factory patches.

mod common;

use noctum_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    sequencer::{PatternBank, RunMode},
};
use noctum_selkie::{FACTORY_PATCHES, FactoryPatch, SynthEngine, delay_memory_len};

use crate::common::peak;

const RATE: f32 = 48_000.0;
/// Long enough for the slowest of them to have gone round.
const SECONDS: usize = 16;

type Engine = SynthEngine<Vec<f32>, Box<PatternBank>>;

/// Plays the sequence of `factory` as a player would, Play or a key, and gives
/// the loudest sample while it ran.
fn play(factory: &FactoryPatch, engine: &mut Engine) -> f32 {
    match factory.sequence.run {
        RunMode::Free => transport(engine, TransportCommand::Start),
        _ => {
            for key in [48, 55, 63] {
                engine.note_on(key, 0.9);
            }
        }
    }
    let mut samples = vec![0.0; 2 * RATE as usize];
    let mut highest = 0.0_f32;
    for _ in 0..SECONDS {
        engine.process_interleaved(&mut samples, 2);
        highest = highest.max(peak(&samples));
    }
    highest
}

fn engine(factory: &FactoryPatch) -> Engine {
    let memory = vec![0.0; delay_memory_len(RATE)];
    let mut engine = Engine::with_patterns(RATE, memory).unwrap();
    engine.apply_patch(&factory.patch);
    let program = factory.program();
    engine.set_patterns(Some(Box::new(program.patterns)));
    engine
}

fn transport(engine: &mut Engine, command: TransportCommand) {
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command,
    });
}

#[test]
fn every_sequence_has_every_row_that_is_written() {
    for factory in &FACTORY_PATCHES {
        let sequence = factory.sequence;
        let rows = usize::from(!sequence.notes.is_empty()) + sequence.lanes.len();
        let pattern = factory.pattern();
        assert!(rows > 0, "{}", factory.path);
        assert_eq!(pattern.rows.len(), rows, "{}", factory.path);
        let longest = sequence.notes.len().max(
            sequence
                .lanes
                .iter()
                .map(|lane| lane.values.len())
                .max()
                .unwrap_or(0),
        );
        assert!(longest <= 32, "{}: {longest}", factory.path);
        let steps: Vec<usize> = pattern
            .rows
            .iter()
            .map(|row| usize::from(row.settings.step_count))
            .collect();
        let written: Vec<usize> = (!sequence.notes.is_empty())
            .then_some(sequence.notes.len())
            .into_iter()
            .chain(sequence.lanes.iter().map(|lane| lane.values.len()))
            .collect();
        assert_eq!(steps, written, "{}", factory.path);
    }
}

#[test]
fn the_rows_of_an_arpeggio_run_while_it_plays() {
    let arpeggios = FACTORY_PATCHES.iter().filter(|it| it.patch.arp.enabled);
    for factory in arpeggios {
        let path = factory.path;
        let mut engine = engine(factory);
        let mut samples = vec![0.0; 2 * RATE as usize];
        engine.note_on(48, 0.9);
        engine.process_interleaved(&mut samples, 2);
        let early = engine.pattern_position().expect(path);
        engine.process_interleaved(&mut samples, 2);
        // It goes on, and does not start over with each step of the arpeggio.
        let late = engine.pattern_position().expect(path);
        assert_ne!(early, late, "{path}");

        engine.note_off(48);
        engine.process_interleaved(&mut samples, 2);
        assert!(engine.pattern_position().is_none(), "{path}");
    }
}

#[test]
fn every_sequence_plays_without_clipping_and_ends() {
    for factory in &FACTORY_PATCHES {
        let path = factory.path;
        let mut engine = engine(factory);
        let highest = play(factory, &mut engine);
        println!("{path:<22} peak {highest:.2}");
        assert!(highest > 0.02, "{path} is not heard");
        assert!(highest < 0.9, "{path}: {highest}");

        transport(&mut engine, TransportCommand::Stop);
        for key in [48, 55, 63] {
            engine.note_off(key);
        }
        let mut samples = vec![0.0; 2 * RATE as usize];
        let mut seconds = 0;
        while engine.is_sounding() {
            engine.process_interleaved(&mut samples, 2);
            seconds += 1;
            assert!(seconds <= 30, "{path} rings on");
        }
    }
}
