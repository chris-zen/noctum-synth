//! Loading a program into one layer while the other plays on.
//!
//! The layer that must not notice is heard alone: the other one has no volume,
//! before the change and after it.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use noctum_core::{
    VOICE_PACKS,
    control::ControlMessage,
    midi::{
        MidiChannel,
        clock::{MidiClockMode, MidiRealtimeEvent},
    },
    sequencer::{NoteStep, PatternEdit, PatternPosition, RowSettings, StepLength},
};
use noctum_hesper::instrument::{
    EffectParam, EffectType, GlobalParam, LayerId, LayerMode, LayerParam, LayerPatch, LayerTarget,
    MultiMode, PARAM_COUNT, ParamId, Patch, ProgramPatterns, RecordedKey, SynthEngineWithMemory,
    TransportCommand,
};

type Engine<const LAYERS: usize = 2> =
    SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, LAYERS, Box<ProgramPatterns>>;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const LAYERS: [LayerId; 2] = [LayerId::A, LayerId::B];
const BLOCK: usize = 128;
/// The block before which the other changes come, with notes and patterns well
/// under way.
const CHANGE: usize = 75;
/// Enough for several steps after the change.
const BLOCKS: usize = 350;
/// Enough for both fades and the next step.
const PENDING_BLOCKS: usize = 170;
/// Blocks from the start of a change of the keyboard mode in which the program
/// is loaded, one after the other: from before its fade to after it.
const FADE_BLOCKS: usize = 13;

#[test]
fn the_other_layer_plays_on_bit_for_bit() {
    for layer in LAYERS {
        for arpeggio in [false, true] {
            for multi_mode in [false, true] {
                let session = Session {
                    arpeggio,
                    multi_mode,
                    ..Session::heard(other(layer))
                };
                let untouched = session.play(|_, _| {});
                assert!(untouched.is_audible());
                let changed = session.play(|engine, block| {
                    if block == CHANGE {
                        load(engine, layer, 0.0);
                    }
                });
                changed.assert_same(&untouched, 0, &format!("{session:?}"));
            }
        }
    }
}

#[test]
fn the_other_layer_plays_on_while_the_layers_change() {
    for layer in LAYERS {
        for staged in [false, true] {
            for pending in [Pending::Mode, Pending::Program, Pending::PlainProgram] {
                let session = Session {
                    staged,
                    blocks: PENDING_BLOCKS,
                    ..Session::heard(other(layer))
                };
                let untouched = session.play(|engine, block| {
                    if block == CHANGE {
                        pending.request(engine, &session);
                    }
                });
                assert!(untouched.is_audible());
                for wait in 0..FADE_BLOCKS {
                    let changed = session.play(|engine, block| {
                        if block == CHANGE {
                            pending.request(engine, &session);
                        }
                        if block == CHANGE + wait {
                            load(engine, layer, 0.0);
                        }
                    });
                    let case = format!("{pending:?}, {wait} blocks later, {session:?}");
                    changed.assert_same(&untouched, 0, &case);
                }
            }
        }
    }
}

#[test]
fn the_layer_plays_as_after_a_change_of_the_whole_program() {
    for layer in LAYERS {
        for arpeggio in [false, true] {
            let session = Session {
                arpeggio,
                ..Session::heard(layer)
            };
            let whole = session.play(|engine, block| {
                if block == CHANGE {
                    load_whole(engine, layer);
                }
            });
            let one = session.play(|engine, block| {
                if block == CHANGE {
                    load(engine, layer, 0.8);
                }
            });
            assert!(whole.is_audible());
            one.assert_same(&whole, 0, &format!("{session:?}"));
        }
    }
}

#[test]
fn the_layer_plays_as_after_a_change_of_the_whole_program_while_the_layers_change() {
    for layer in LAYERS {
        for staged in [false, true] {
            for pending in [Pending::Mode, Pending::Program, Pending::PlainProgram] {
                // Effects run on through the setup, so they tell when the layer
                // got its program. Even switched off, in the last bits.
                let session = Session {
                    staged,
                    blocks: PENDING_BLOCKS,
                    effects: false,
                    ..Session::heard(layer)
                };
                // Layer A sounds right until the setup.
                let audible = Session {
                    heard: LayerId::A,
                    ..session
                };
                let request = audible.play(|engine, block| {
                    if block == CHANGE {
                        Pending::Mode.request(engine, &audible);
                    }
                });
                let set_up = request.first_silent_block_after(CHANGE) + usize::from(staged);
                assert!(set_up < CHANGE + FADE_BLOCKS - 1);
                for change in CHANGE..=set_up {
                    let play = |load: fn(&mut Engine, LayerId)| {
                        session.play(|engine, block| {
                            if block == CHANGE {
                                pending.request(engine, &session);
                            }
                            if block == change {
                                load(engine, layer);
                            }
                        })
                    };
                    let one = play(|engine, layer| {
                        load(engine, layer, 0.8);
                        without_effects(engine, layer);
                    });
                    let whole = play(|engine, layer| {
                        load_whole(engine, layer);
                        without_effects(engine, layer);
                    });
                    assert!(whole.is_audible());
                    let case = format!("{pending:?} at {change} of {set_up}, {session:?}");
                    // Until then the layer already plays the new sound, where a
                    // whole program would wait.
                    one.assert_close(&whole, set_up, &case);
                }
            }
        }
    }
}

#[test]
fn before_the_first_sample_it_is_as_if_the_program_had_it() {
    for layer in LAYERS {
        let session = Session::heard(layer);
        let mut expected = session.engine();
        load_whole(&mut expected, layer);
        let mut engine = session.engine();
        load(&mut engine, layer, 0.8);
        let expected = session.play_on(expected, |_, _| {});
        assert!(expected.is_audible());
        session
            .play_on(engine, |_, _| {})
            .assert_same(&expected, 0, &format!("{session:?}"));

        let session = Session::heard(other(layer));
        let untouched = session.play(|_, _| {});
        let mut engine = session.engine();
        load(&mut engine, layer, 0.0);
        session
            .play_on(engine, |_, _| {})
            .assert_same(&untouched, 0, &format!("{session:?}"));
    }
}

#[test]
fn a_program_without_patterns_gets_only_those_of_the_layer() {
    for layer in LAYERS {
        let session = Session {
            patterns: false,
            ..Session::heard(other(layer))
        };
        let untouched = session.play(|_, _| {});
        assert!(untouched.is_audible());
        let changed = session.play(|engine, block| {
            if block == CHANGE {
                assert!(engine.patterns().is_none());
                load(engine, layer, 0.0);
                assert!(engine.take_used_patterns().is_none());
                let patterns = engine.patterns().unwrap();
                assert_eq!(patterns.layer(layer), &new_patterns().layer_a);
                assert!(patterns.layer(other(layer)).is_empty());
                assert!(engine.pattern_position(layer).is_some());
            }
        });
        changed.assert_same(&untouched, 0, &format!("{session:?}"));
    }
}

#[test]
fn only_the_layer_changes_in_the_program() {
    for layer in LAYERS {
        let session = Session::heard(LayerId::A);
        let mut engine = session.engine();
        engine.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
        engine.handle_control(GlobalParam::SplitPoint(48));
        play(&mut engine, 8);
        let patterns = engine.patterns().unwrap().clone();
        let mut expected = engine.patch().clone();
        *expected.layer_mut(layer) = new_layer(0.8);

        load(&mut engine, layer, 0.8);

        assert_eq!(format!("{:?}", engine.patch()), format!("{expected:?}"));
        assert_eq!(engine.edit_layer(), LayerId::B);
        let now = engine.patterns().unwrap();
        assert_eq!(now.layer(layer), &new_patterns().layer_a);
        assert_eq!(now.layer(other(layer)), patterns.layer(other(layer)));
        // What was lent comes back at once, with the patterns it replaced.
        let used = engine.take_used_patterns().unwrap();
        assert_eq!(&used.layer_a, patterns.layer(layer));
        assert!(engine.take_used_patterns().is_none());
    }
}

#[test]
fn a_layer_that_does_not_play_has_the_program_once_it_does() {
    let session = Session {
        mode: LayerMode::Normal,
        ..Session::heard(LayerId::A)
    };
    let untouched = session.play(|_, _| {});
    let changed = session.play(|engine, block| {
        if block == CHANGE {
            load(engine, LayerId::B, 0.8);
            assert_eq!(engine.playback_status().rendered_mask, 0b01);
        }
    });
    assert!(untouched.is_audible());
    changed.assert_same(&untouched, 0, "Normal");

    let mut engine = session.engine();
    play(&mut engine, 8);
    load(&mut engine, LayerId::B, 0.8);
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
    play(&mut engine, FADE_BLOCKS);
    transport(&mut engine, TransportCommand::Start);
    play(&mut engine, 8);
    let notes: Vec<_> = engine.active_notes().iter().collect();
    assert!(notes.contains(&79), "{notes:?}");
}

#[test]
fn an_engine_with_one_layer_takes_it_for_the_layer_that_it_plays() {
    for (layer, plays) in [(LayerId::A, true), (LayerId::B, false)] {
        let session = Session::heard(LayerId::A);
        let mut engine = Engine::<1>::new_with_effects_memory(48_000.0, vec![0.0; 9_600]).unwrap();
        engine.apply_patch_with_patterns(session.patch(), session.program_patterns());
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command: TransportCommand::Start,
        });
        engine.process_interleaved(&mut [0.0; BLOCK * 2], 2);
        engine.change_layer_program(layer, &new_layer(0.8), new_patterns());
        engine.process_interleaved(&mut [0.0; BLOCK * 2], 2);
        assert_eq!(engine.active_notes().contains(&79), plays);
    }
}

#[test]
fn a_sequencer_that_was_stopped_stays_so() {
    let session = Session::heard(LayerId::A);
    let mut engine = session.engine();
    play(&mut engine, 8);
    transport(&mut engine, TransportCommand::Stop);
    load(&mut engine, LayerId::B, 0.8);
    play(&mut engine, 8);
    assert!(LAYERS.iter().all(|&layer| !engine.sequencer_running(layer)));
}

#[test]
fn a_load_neither_allocates_nor_frees_memory() {
    for layer in LAYERS {
        for patterns in [true, false] {
            let session = Session {
                patterns,
                ..Session::heard(LayerId::A)
            };
            let mut engine = session.engine();
            play(&mut engine, 8);
            let patch = new_layer(0.8);
            let mut lent = new_patterns();
            if !patterns {
                // The engine keeps them, and would have to empty this.
                lent.layer_b.clear();
            }
            let before = CountingAllocator::calls();
            engine.change_layer_program(layer, &patch, lent);
            assert_eq!(CountingAllocator::calls(), before);
            assert_eq!(engine.take_used_patterns().is_some(), patterns);
        }
    }
}

/// A mode that is taken back leaves nothing for a later one to start.
#[test]
fn a_change_of_layers_that_is_cancelled_starts_no_sequencer_later() {
    let session = Session::heard(LayerId::A);
    let mut engine = session.engine();
    play(&mut engine, 8);
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Split));
    load(&mut engine, LayerId::B, 0.8);
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
    play(&mut engine, FADE_BLOCKS);
    assert!(LAYERS.iter().all(|&layer| engine.sequencer_running(layer)));
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Split));
    play(&mut engine, FADE_BLOCKS);
    assert!(LAYERS.iter().all(|&layer| !engine.sequencer_running(layer)));
}

/// A pulse every 1000 frames, 6 to a sixteenth note.
#[test]
fn the_pattern_starts_on_the_beat_of_the_midi_clock() {
    for at in 48..54u64 {
        let session = Session::heard(LayerId::A);
        let mut engine = session.engine();
        transport(&mut engine, TransportCommand::Stop);
        engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
        engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Start));
        let mut last = None;
        let mut changes = Vec::new();
        for pulse in 0..96u64 {
            if pulse == at {
                load(&mut engine, LayerId::B, 0.8);
                last = None;
            }
            engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: pulse * 1_000_000 / 48,
                },
            ));
            engine.process_interleaved(&mut [0.0; 2_000], 2);
            let step = |layer| {
                let position = engine.pattern_position(layer);
                position.and_then(|position| position.steps[0])
            };
            assert_eq!(step(LayerId::A).map(u64::from), Some(pulse / 6 % 16));
            if pulse >= at && step(LayerId::B) != last {
                last = step(LayerId::B);
                changes.push((pulse, last));
            }
        }
        changes.retain(|(_, step)| step.is_some());
        let (first, step) = changes[0];
        assert_eq!(step, Some(0), "at {at}: {changes:?}");
        assert!((at..at + 6).contains(&first), "at {at}: {changes:?}");
        assert!(
            changes.iter().all(|(pulse, _)| pulse % 6 == 0),
            "at {at}: {changes:?}"
        );
    }
}

/// Everything a host can send, in any order, with and without loads into a
/// layer that is not heard.
#[test]
fn the_other_layer_plays_on_in_random_sessions() {
    let mut audible = 0;
    for seed in 0..60 {
        for layer in LAYERS {
            let untouched = random_session(seed, layer, false);
            let changed = random_session(seed, layer, true);
            assert_eq!(untouched.len(), changed.len());
            for (block, (untouched, changed)) in untouched.iter().zip(&changed).enumerate() {
                assert_eq!(untouched, changed, "seed {seed}, {layer:?}, block {block}");
            }
            audible += usize::from(untouched.iter().any(|block| block.loud));
        }
    }
    assert!(audible > 90, "only {audible} sessions of 120 make a sound");
}

/// Counts what the thread asks of the allocator.
struct CountingAllocator;

thread_local! {
    static ALLOCATOR_CALLS: Cell<usize> = const { Cell::new(0) };
}

impl CountingAllocator {
    fn calls() -> usize {
        ALLOCATOR_CALLS.get()
    }
}

// SAFETY: every call goes on to the system's allocator as it came.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATOR_CALLS.set(ALLOCATOR_CALLS.get() + 1);
        // SAFETY: the caller's contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        ALLOCATOR_CALLS.set(ALLOCATOR_CALLS.get() + 1);
        // SAFETY: the caller's contract.
        unsafe { System.dealloc(memory, layout) }
    }
}

/// How the engine plays before anything changes.
#[derive(Debug, Clone, Copy)]
struct Session {
    /// The only layer with volume.
    heard: LayerId,
    mode: LayerMode,
    /// Each layer on a channel, rather than `mode`.
    multi_mode: bool,
    /// The keys play an arpeggio, and no pattern takes them.
    arpeggio: bool,
    patterns: bool,
    effects: bool,
    staged: bool,
    blocks: usize,
}

impl Session {
    fn heard(heard: LayerId) -> Self {
        Self {
            heard,
            mode: LayerMode::Stack,
            multi_mode: false,
            arpeggio: false,
            patterns: true,
            effects: true,
            staged: false,
            blocks: BLOCKS,
        }
    }

    /// Plays the session, with `change` called before every block.
    fn play(&self, change: impl FnMut(&mut Engine, usize)) -> Recording {
        self.play_on(self.engine(), change)
    }

    fn play_on(&self, mut engine: Engine, mut change: impl FnMut(&mut Engine, usize)) -> Recording {
        let mut blocks = Vec::with_capacity(self.blocks);
        for block in 0..self.blocks {
            // Keys go down before the change and come up after it.
            match block {
                20 => self.keys(&mut engine, &[50, 57], true),
                150 => self.keys(&mut engine, &[57], false),
                _ => {}
            }
            change(&mut engine, block);
            let mut output = [0.0; BLOCK * 2];
            engine.process_interleaved(&mut output, 2);
            blocks.push(Block::new(&engine, self.heard, &output));
        }
        Recording(blocks)
    }

    fn keys(&self, engine: &mut Engine, notes: &[u8], down: bool) {
        for &note in notes {
            let message = if down {
                ControlMessage::NoteOn {
                    note,
                    velocity: 0.8,
                }
            } else {
                ControlMessage::NoteOff { note }
            };
            if self.multi_mode {
                for index in [0, 1] {
                    engine.handle_channel_control(MidiChannel::from_index(index), message);
                }
            } else {
                engine.handle_control(message);
            }
        }
    }

    fn engine(&self) -> Engine {
        let mut engine = new_engine();
        engine.set_staged_topology_commit(self.staged);
        if self.multi_mode {
            engine.handle_control(GlobalParam::MultiMode(Some(MultiMode::new(
                MidiChannel::from_index(0),
            ))));
        }
        if self.patterns {
            engine.apply_patch_with_patterns(self.patch(), self.program_patterns());
        } else {
            engine.apply_patch(&self.patch());
        }
        transport(&mut engine, TransportCommand::Start);
        engine
    }

    fn patch(&self) -> Patch {
        let mut patch = Patch {
            mode: self.mode,
            ..Patch::default()
        };
        for (layer, bpm) in [(LayerId::A, 120.0), (LayerId::B, 133.0)] {
            let layer_patch = patch.layer_mut(layer);
            layer_patch.bpm = bpm;
            layer_patch.program_volume = if layer == self.heard { 0.8 } else { 0.0 };
            layer_patch.arp.enabled = self.arpeggio;
            layer_patch.effects.enabled = self.effects;
            layer_patch.effects.effect_type = EffectType::DelayMono;
            layer_patch.effects.mix = 0.5;
        }
        patch
    }

    fn program_patterns(&self) -> Box<ProgramPatterns> {
        let mut patterns = Box::new(ProgramPatterns::default());
        if !self.arpeggio {
            add_row(&mut patterns, LayerId::A, 60, &[0, 3, 4]);
            add_row(&mut patterns, LayerId::B, 64, &[0, 1, 3, 6]);
        }
        patterns
    }
}

/// What makes the layers change.
#[derive(Debug, Clone, Copy)]
enum Pending {
    Mode,
    Program,
    /// One without patterns.
    PlainProgram,
}

impl Pending {
    fn request(self, engine: &mut Engine, session: &Session) {
        let mut patch = session.patch();
        patch.mode = LayerMode::Split;
        patch.layer_mut(session.heard).filter.cutoff = 900.0;
        match self {
            Self::Mode => engine.handle_control(GlobalParam::LayerMode(LayerMode::Split)),
            Self::Program => {
                let mut patterns = session.program_patterns();
                add_row(&mut patterns, LayerId::A, 72, &[1, 2]);
                add_row(&mut patterns, LayerId::B, 76, &[2, 5]);
                engine.change_program_with_patterns(patch, patterns);
            }
            Self::PlainProgram => engine.change_program(patch),
        }
    }
}

struct Recording(Vec<Block>);

impl Recording {
    fn is_audible(&self) -> bool {
        self.0[CHANGE..].iter().filter(|block| block.loud).count() > 10
    }

    /// The block in which the voices were reset. The layers are set up in it too,
    /// or in the next one if that is staged.
    fn first_silent_block_after(&self, start: usize) -> usize {
        (start..self.0.len())
            .find(|&block| self.0[block].is_silent())
            .unwrap()
    }

    fn assert_same(&self, expected: &Self, from: usize, case: &str) {
        assert_eq!(self.0.len(), expected.0.len());
        for block in from..self.0.len() {
            assert_eq!(self.0[block], expected.0[block], "block {block}: {case}");
        }
    }

    fn assert_close(&self, expected: &Self, from: usize, case: &str) {
        assert_eq!(self.0.len(), expected.0.len());
        for (block, (is, expected)) in self.0.iter().zip(&expected.0).enumerate().skip(from) {
            assert_eq!(is.voices, expected.voices, "block {block}: {case}");
            assert_eq!(is.position, expected.position, "block {block}: {case}");
            for (&is, &expected) in is.output.iter().zip(&expected.output) {
                let error = f32::from_bits(is) - f32::from_bits(expected);
                assert!(error.abs() < 1.0e-5, "block {block}: {error}, {case}");
            }
        }
    }
}

/// What the layer that is heard did in a block.
#[derive(Debug, PartialEq)]
struct Block {
    output: Vec<u32>,
    voices: usize,
    /// Of a layer with patterns: without any nothing plays, but whether the
    /// steps count depends on what the program has for the other layer.
    position: Option<PatternPosition>,
    recorded: Vec<RecordedKey>,
    loud: bool,
}

impl Block {
    fn new(engine: &Engine, heard: LayerId, output: &[f32]) -> Self {
        let patterns = engine.patterns();
        let plays = patterns.is_some_and(|patterns| !patterns.layer(heard).is_empty());
        Self {
            output: output.iter().map(|sample| sample.to_bits()).collect(),
            voices: engine.layer_active_voice_count(heard),
            position: engine.pattern_position(heard).filter(|_| plays),
            recorded: Vec::new(),
            loud: output.iter().any(|sample| sample.abs() > 1.0e-3),
        }
    }

    fn is_silent(&self) -> bool {
        self.output.iter().all(|&bits| f32::from_bits(bits) == 0.0)
    }
}

fn random_session(seed: u64, silent: LayerId, loads: bool) -> Vec<Block> {
    const MODES: [LayerMode; 3] = [LayerMode::Normal, LayerMode::Stack, LayerMode::Split];
    let heard = other(silent);
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut engine = new_engine();
    engine.set_staged_topology_commit(seed.is_multiple_of(2));
    let session = Session::heard(heard);
    engine.apply_patch_with_patterns(session.patch(), session.program_patterns());
    let mut clock = 0;
    let mut plain_program = false;
    let mut blocks = Vec::new();
    for _ in 0..200 {
        let layer = LAYERS[random.below(2)];
        let target = LayerTarget::Explicit(layer.into());
        let note = 40 + random.below(24) as u8;
        let channel = MidiChannel::from_index(random.below(5) as u8);
        // The two sessions draw the same numbers.
        let load_now = random.below(6) == 0;
        let message = match random.below(40) {
            0..=9 => ControlMessage::NoteOn {
                note,
                velocity: random.unit(),
            },
            10..=15 => ControlMessage::NoteOff { note },
            16..=18 => ControlMessage::SustainPedal {
                pressed: random.below(2) == 0,
            },
            19 => ControlMessage::AllNotesOff,
            20 => ControlMessage::ModWheel {
                value: random.unit(),
            },
            21..=23 => GlobalParam::LayerMode(MODES[random.below(3)]).into(),
            24 => GlobalParam::SplitPoint(40 + random.below(24) as u8).into(),
            25 => ControlMessage::SetEditLayer(layer.into()),
            26 | 27 => GlobalParam::MultiMode(
                (random.below(3) != 0)
                    .then(|| MultiMode::new(MidiChannel::from_index(random.below(2) as u8 * 3))),
            )
            .into(),
            28..=30 => ControlMessage::RunSequencer {
                target,
                command: [
                    TransportCommand::Start,
                    TransportCommand::Continue,
                    TransportCommand::Stop,
                ][random.below(3)],
            },
            // A program without patterns has nowhere to record to, until a load
            // brings some.
            31 if plain_program => continue,
            31 => ControlMessage::RecordPattern {
                target,
                recording: random.below(2) == 0,
            },
            32 => GlobalParam::MidiClockMode(
                MidiClockMode::ALL[random.below(MidiClockMode::ALL.len())],
            )
            .into(),
            33 | 34 => {
                clock += 20_833;
                ControlMessage::MidiRealtime(MidiRealtimeEvent::TimingClock {
                    timestamp_micros: clock,
                })
            }
            35 | 36 => {
                let param = ParamId::ALL[random.below(PARAM_COUNT)];
                let spec = param.spec();
                let value = spec.min + (spec.max - spec.min) * random.unit();
                if param == ParamId::Layer(LayerParam::ProgramVolume) {
                    continue;
                }
                ControlMessage::SetParam {
                    target,
                    param: param.into(),
                    value,
                }
            }
            _ => {
                let session = Session {
                    mode: MODES[random.below(3)],
                    arpeggio: random.below(3) == 0,
                    ..session
                };
                plain_program = random.below(3) == 0;
                if plain_program {
                    engine.change_program(session.patch());
                } else {
                    let patterns = session.program_patterns();
                    engine.change_program_with_patterns(session.patch(), patterns);
                }
                while engine.take_used_patterns().is_some() {}
                GlobalParam::MasterVolume(1.0).into()
            }
        };
        if random.below(3) == 0 {
            engine.handle_control(message);
        } else {
            engine.handle_channel_control(channel, message);
        }
        if loads && load_now {
            load(&mut engine, silent, 0.0);
        }
        let mut output = [0.0; BLOCK * 2];
        engine.process_interleaved(&mut output, 2);
        while engine.take_used_patterns().is_some() {}
        let mut block = Block::new(&engine, heard, &output);
        while let Some(key) = engine.pop_recorded_key() {
            if key.layer == heard {
                block.recorded.push(key);
            }
        }
        blocks.push(block);
    }
    blocks
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: usize) -> usize {
        ((self.next() >> 11) % end as u64) as usize
    }

    fn unit(&mut self) -> f32 {
        self.below(10_001) as f32 / 10_000.0
    }
}

fn new_engine() -> Engine {
    Engine::new_with_effects_memory(48_000.0, vec![0.0; 48_000 * 2]).unwrap()
}

/// Loads layer A of the new program into `layer`.
fn load(engine: &mut Engine, layer: LayerId, volume: f32) {
    engine.change_layer_program(layer, &new_layer(volume), new_patterns());
}

/// Loads the program that [`load`] should end up with, as a whole.
fn load_whole(engine: &mut Engine, layer: LayerId) {
    let mut patch = engine.patch().clone();
    *patch.layer_mut(layer) = new_layer(0.8);
    let mut patterns = Box::new(engine.patterns().cloned().unwrap_or_default());
    *patterns.layer_mut(layer) = new_patterns().layer_a;
    engine.change_program_with_patterns(patch, patterns);
}

fn without_effects(engine: &mut Engine, layer: LayerId) {
    engine.handle_control(ControlMessage::SetParam {
        target: LayerTarget::Explicit(layer.into()),
        param: ParamId::Effect(EffectParam::Enabled).into(),
        value: 0.0,
    });
}

/// Layer A of the program that is loaded.
fn new_layer(volume: f32) -> LayerPatch {
    let mut patch = LayerPatch {
        program_volume: volume,
        bpm: 140.0,
        ..LayerPatch::default()
    };
    patch.filter.cutoff = 1_500.0;
    patch.osc2.frequency = 7.0;
    patch.effects.enabled = true;
    patch.effects.effect_type = EffectType::Chorus;
    patch.effects.mix = 0.4;
    patch
}

/// Its patterns, with some on layer B, which must not play.
fn new_patterns() -> Box<ProgramPatterns> {
    let mut patterns = Box::new(ProgramPatterns::default());
    add_row(&mut patterns, LayerId::A, 79, &[0, 2, 5]);
    add_row(&mut patterns, LayerId::B, 90, &[0, 1, 2, 3]);
    patterns
}

fn add_row(patterns: &mut ProgramPatterns, layer: LayerId, note: u8, steps: &[u8]) {
    let pattern = patterns.layer_mut(layer).selected_mut();
    let row = pattern.rows.len() as u8;
    let settings = RowSettings::for_note(note);
    assert!(pattern.apply(PatternEdit::InsertRow { row, settings }));
    for &step in steps {
        let value = NoteStep {
            on: true,
            length: StepLength::from_steps(0.7),
            ..NoteStep::default()
        };
        assert!(pattern.apply(PatternEdit::SetNoteStep { row, step, value }));
    }
}

fn play(engine: &mut Engine, blocks: usize) {
    for _ in 0..blocks {
        engine.process_interleaved(&mut [0.0; BLOCK * 2], 2);
    }
}

fn transport(engine: &mut Engine, command: TransportCommand) {
    for layer in LAYERS {
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Explicit(layer.into()),
            command,
        });
    }
}

fn other(layer: LayerId) -> LayerId {
    match layer {
        LayerId::A => LayerId::B,
        LayerId::B => LayerId::A,
    }
}
