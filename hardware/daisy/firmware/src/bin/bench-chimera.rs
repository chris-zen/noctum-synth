//! Times the Chimera engine, with its delay memory in SDRAM, where the delay
//! and the reverb put it: every pair of an exciter and a resonator with the effects
//! off, then with both on, and then with the engines' own settings at their
//! ends too. Each pair is played held, with its macros moving,
//! with notes every block, while its engines change, with an LFO and an
//! envelope that move every destination of the modulation, and by the
//! arpeggiator, also while its engines change, and by a full pattern that moves
//! parameters while they do. Results are cycles per sample, of the
//! 10,000 there are at 48 kHz, and a hash of all that was rendered: a change that only
//! makes the engine faster keeps it. See PERFORMANCE.md.
#![no_std]
#![no_main]

use core::hint::black_box;

use cortex_m::peripheral::DWT;
use defmt_rtt as _;
use embassy_daisy::{Board, audio::BLOCK_LENGTH};
// For the start-up code that copies the audio code to ITCM.
use noctum_micro as _;
use panic_probe as _;
use synth_chimera::{
    CONTROL_PERIOD, ClockDivision, ExciterEngine, LfoWaveform, ModDestination, ModSlot, ModSource,
    ParamId, Patch, ResonatorEngine, SynthEngine, delay_memory_len, pattern_target_index,
};
use synth_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    sequencer::{
        MAX_ROWS, NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternBank,
        PatternEdit, Percent, RowSettings,
    },
};

const SAMPLE_RATE_HZ: f32 = 48_000.0;
/// Room for [`delay_memory_len`] at this rate.
const MEMORY_SAMPLES: usize = 130_000;
const WARMUP_BLOCKS: usize = 128;
const MEASURED_BLOCKS: usize = 512;
/// Past the longest delay that the cases use, so that its memory has sound.
const EFFECT_WARMUP_BLOCKS: usize = 1_000;
/// Words that a case must have in its name to run, with commas between them, as in
/// `Saw,Modal,sdram+fx`: without any, all do.
const ONLY: Option<&str> = option_env!("NOCTUM_BENCH_ONLY");
/// Blocks in which a change of engine is over.
const FADE_BLOCKS: usize = 60;

type Engine<'a> = SynthEngine<&'a mut [f32]>;

#[cortex_m_rt::entry]
fn main() -> ! {
    let mut core = cortex_m::Peripherals::take().expect("Cortex-M peripherals already initialized");
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    core.SCB.enable_icache();
    let parts = Board::take().expect("Daisy board already initialized");
    let mut sdram = parts
        .sdram
        .init(&mut core.MPU, &mut core.SCB, &mut core.CPUID)
        .expect("SDRAM data/address-line test failed");
    let memory = sdram
        .allocate_f32(MEMORY_SAMPLES)
        .expect("SDRAM allocation failed");
    let mut patterns = sdram
        .allocate::<PatternBank>()
        .expect("SDRAM pattern allocation failed")
        .write(PatternBank::from_patterns([full_pattern()], 0));
    defmt::info!(
        "Chimera benchmark engine_bytes={} delay_samples={} frames={}",
        size_of::<Engine<'static>>(),
        delay_memory_len(SAMPLE_RATE_HZ),
        BLOCK_LENGTH,
    );

    for (place, effects, settings) in [
        ("sdram", false, false),
        ("sdram+fx", true, false),
        ("sdram+fx+settings", true, true),
    ] {
        for exciter in ExciterEngine::ALL {
            for resonator in ResonatorEngine::ALL {
                if is_wanted(&[exciter.name(), resonator.name(), place]) {
                    let pair = (exciter, resonator);
                    patterns = run_case(place, memory, patterns, effects, settings, pair);
                }
            }
        }
    }
    setting_costs(memory);
    // What each effect costs beside a voice that costs little.
    for (name, delay, reverb) in [
        ("none", 0.0, 0.0),
        ("delay", 0.5, 0.0),
        ("reverb", 0.0, 0.5),
        ("both", 0.5, 0.5),
    ] {
        if !is_wanted(&["effect", name]) {
            continue;
        }
        let mut engine =
            SynthEngine::new(SAMPLE_RATE_HZ, &mut *memory).expect("the memory is long enough");
        let mut patch = Patch::default();
        patch.resonator.engine = ResonatorEngine::Dry;
        patch.exciter.contour = 1.0;
        patch.delay.mix = delay;
        patch.delay.time = 0.5;
        patch.delay.feedback = 0.6;
        patch.reverb.mix = reverb;
        engine.apply_patch(&patch);
        engine.note_on(48, 1.0);
        for _ in 0..EFFECT_WARMUP_BLOCKS {
            render(&mut engine);
        }
        let held = measure(&mut engine, MEASURED_BLOCKS, |_, _| {});
        defmt::info!(
            "case=effect-{} cycles_per_sample held={} held_max={} hash={=u32:08x}",
            name,
            held.average,
            held.maximum,
            held.hash,
        );
    }
    defmt::info!("Chimera benchmark complete");
    loop {
        cortex_m::asm::wfi();
    }
}

fn is_wanted(words: &[&str]) -> bool {
    ONLY.is_none_or(|only| only.split(',').all(|word| words.contains(&word)))
}

/// What each setting of an engine adds, at the end of its range, to that engine
/// beside one that costs little.
fn setting_costs(memory: &mut [f32]) {
    let exciters = ExciterEngine::ALL.map(|engine| (engine, ResonatorEngine::Dry));
    let resonators = ResonatorEngine::ALL.map(|engine| (ExciterEngine::Noise, engine));
    for (exciter, resonator) in exciters.into_iter().chain(resonators) {
        if !is_wanted(&["setting", exciter.name(), resonator.name()]) {
            continue;
        }
        let settings = if resonator == ResonatorEngine::Dry {
            exciter.settings()
        } else {
            resonator.settings()
        };
        for setting in [None].into_iter().chain(settings.iter().map(Some)) {
            let mut engine =
                SynthEngine::new(SAMPLE_RATE_HZ, &mut *memory).expect("the memory is long enough");
            let mut patch = Patch::default();
            patch.exciter.engine = exciter;
            patch.exciter.contour = 1.0;
            patch.resonator.engine = resonator;
            patch.resonator.structure = 0.5;
            if let Some(&id) = setting {
                patch.set_param(id, id.spec().max);
            }
            engine.apply_patch(&patch);
            engine.note_on(48, 1.0);
            for _ in 0..WARMUP_BLOCKS {
                render(&mut engine);
            }
            let held = measure(&mut engine, MEASURED_BLOCKS, |_, _| {});
            let moving = measure(&mut engine, MEASURED_BLOCKS, move_macros);
            defmt::info!(
                "case=setting-{}-{}-{} cycles_per_sample held={} held_max={} moving={} moving_max={} hash={=u32:08x}",
                exciter.name(),
                resonator.name(),
                setting.map_or("none", |id| id.spec().key),
                held.average,
                held.maximum,
                moving.average,
                moving.maximum,
                held.hash ^ moving.hash.rotate_left(1),
            );
        }
    }
}

/// The settings that only one engine has, of every engine.
fn engine_settings() -> impl Iterator<Item = ParamId> {
    let exciters = ExciterEngine::ALL.map(ExciterEngine::settings);
    let resonators = ResonatorEngine::ALL.map(ResonatorEngine::settings);
    exciters.into_iter().chain(resonators).flatten().copied()
}

/// A row of parameter steps for each second row, and one of notes for each other, all
/// steps on, the notes as often as they go.
fn full_pattern() -> Pattern {
    let mut pattern = Pattern::default();
    let targets = [
        ParamId::ResonatorDamping,
        ParamId::ExciterColour,
        ParamId::ResonatorBrightness,
        ParamId::DelayMix,
    ];
    for row in 0..MAX_ROWS as u8 {
        let target = targets[usize::from(row / 2) % targets.len()];
        let settings = if row % 2 == 0 {
            RowSettings::for_note(40 + row)
        } else {
            RowSettings::for_param(ParamSettings {
                target: ParamTarget::Destination(pattern_target_index(target)),
                ..ParamSettings::default()
            })
        };
        pattern.apply(PatternEdit::InsertRow { row, settings });
        for step in 0..16 {
            pattern.apply(if row % 2 == 0 {
                let value = NoteStep {
                    on: true,
                    repeats: 8,
                    ..NoteStep::default()
                };
                PatternEdit::SetNoteStep { row, step, value }
            } else {
                let value = ParamStep {
                    on: true,
                    glide: true,
                    value: Percent::from_percent(if step % 2 == 0 { 40.0 } else { -40.0 }),
                    ..ParamStep::default()
                };
                PatternEdit::SetParamStep { row, step, value }
            });
        }
    }
    pattern
}

/// Gives the patterns back. `settings` puts the settings that only one engine has, of every engine, at the
/// ends where they cost the most.
fn run_case(
    place: &str,
    memory: &mut [f32],
    patterns: &'static mut PatternBank,
    effects: bool,
    settings: bool,
    (exciter, resonator): (ExciterEngine, ResonatorEngine),
) -> &'static mut PatternBank {
    let mut engine =
        SynthEngine::new(SAMPLE_RATE_HZ, memory).expect("the rate and the memory are valid");
    let mut patch = Patch::default();
    patch.exciter.engine = exciter;
    patch.exciter.contour = 1.0;
    patch.resonator.engine = resonator;
    patch.resonator.structure = 0.5;
    if effects {
        patch.delay.mix = 0.5;
        patch.delay.feedback = 0.6;
        patch.delay.time = 0.5;
        patch.reverb.mix = 0.5;
    }
    if settings {
        for id in engine_settings() {
            patch.set_param(id, id.spec().max);
        }
    }
    engine.apply_patch(&patch);
    engine.note_on(48, 1.0);
    let warmup = if effects {
        EFFECT_WARMUP_BLOCKS
    } else {
        WARMUP_BLOCKS
    };
    for _ in 0..warmup {
        render(&mut engine);
    }
    let held = measure(&mut engine, MEASURED_BLOCKS, |_, _| {});
    // Every macro on its way: all coefficients are computed anew each period.
    let moving = measure(&mut engine, MEASURED_BLOCKS, move_macros);
    // The knobs of the effects on their way too, and the delay time crossfading
    // without pause.
    let moving_effects = measure(&mut engine, MEASURED_BLOCKS, |engine, block| {
        move_macros(engine, block);
        if effects {
            move_effects(engine, block);
        }
    });
    engine.apply_patch(&patch);
    let strikes = measure(&mut engine, MEASURED_BLOCKS, |engine, block| {
        engine.note_on(36 + (block % 48) as u8, 1.0);
    });
    // Four notes within every block, as a chord from a sequencer.
    let chords = measure(&mut engine, MEASURED_BLOCKS, |engine, block| {
        for key in [0, 4, 7, 12] {
            engine.note_on(36 + key + (block % 48) as u8, 1.0);
        }
    });
    // The arpeggiator at its fastest, a step every 15 ms, over four keys.
    engine.all_notes_off();
    let mut arpeggiated = patch;
    arpeggiated.arp.enabled = true;
    arpeggiated.arp.range = 3;
    arpeggiated.clock.bpm = 250.0;
    arpeggiated.clock.divide = ClockDivision::from_index(ClockDivision::ALL.len() - 1);
    engine.apply_patch(&arpeggiated);
    for key in [0, 4, 7, 12] {
        engine.note_on(36 + key, 1.0);
    }
    for _ in 0..WARMUP_BLOCKS {
        render(&mut engine);
    }
    let arpeggio = measure(&mut engine, MEASURED_BLOCKS, |_, _| {});
    engine.all_notes_off();
    // The LFO moves the macros and the pitch in every period.
    let modulated_patch = modulated(&patch);
    engine.apply_patch(&modulated_patch);
    engine.note_on(48, 1.0);
    for _ in 0..WARMUP_BLOCKS {
        render(&mut engine);
    }
    let modulation = measure(&mut engine, MEASURED_BLOCKS, |_, _| {});
    let modulated_chords = measure(&mut engine, MEASURED_BLOCKS, |engine, block| {
        for key in [0, 4, 7, 12] {
            engine.note_on(36 + key + (block % 48) as u8, 1.0);
        }
    });
    // Both engines change, so two of each sound: to every other pair, with the
    // macros still, turned by the knobs, modulated, and turned together with
    // the effects' knobs.
    let mut change_max = [0; 4];
    let mut hash = [
        held,
        moving,
        moving_effects,
        strikes,
        chords,
        arpeggio,
        modulation,
        modulated_chords,
    ]
    .iter()
    .fold(0, |hash: u32, timing| hash.rotate_left(1) ^ timing.hash);
    for other in other_pairs(&patch, settings) {
        for (kind, maximum) in change_max.iter_mut().enumerate() {
            let is_moving = kind == 1 || kind == 3;
            let [from, to] = if kind == 2 {
                [modulated_patch, modulated(&other)]
            } else {
                [patch, other]
            };
            let change = measure_change(&mut engine, &from, &to, |engine, block| {
                if is_moving {
                    move_macros(engine, block);
                }
                if kind == 3 && effects {
                    move_effects(engine, block);
                }
            });
            *maximum = change.maximum.max(*maximum);
            hash = hash.rotate_left(1) ^ change.hash;
        }
    }
    // The last of these under the arpeggiator, which starts and ends notes meanwhile.
    engine.all_notes_off();
    let under_arpeggio = |patch: &Patch| Patch {
        arp: arpeggiated.arp,
        clock: arpeggiated.clock,
        ..*patch
    };
    engine.apply_patch(&arpeggiated);
    for key in [0, 4, 7, 12] {
        engine.note_on(36 + key, 1.0);
    }
    let mut change_arpeggio_max = 0;
    for other in other_pairs(&patch, settings) {
        let to = under_arpeggio(&other);
        let change = measure_change(&mut engine, &arpeggiated, &to, |engine, block| {
            move_macros(engine, block);
            if effects {
                move_effects(engine, block);
            }
        });
        change_arpeggio_max = change.maximum.max(change_arpeggio_max);
        hash = hash.rotate_left(1) ^ change.hash;
    }
    // And under the pattern. Its hash is one of its own, so that the other still
    // compares with that of a build from before there were patterns.
    engine.all_notes_off();
    let mut sequenced = patch;
    sequenced.clock.bpm = 250.0;
    engine.set_patterns(Some(patterns));
    engine.apply_patch(&sequenced);
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command: TransportCommand::Start,
    });
    let pattern = measure(&mut engine, MEASURED_BLOCKS, |_, _| {});
    let mut pattern_hash = pattern.hash;
    let mut change_pattern_max = 0;
    for other in other_pairs(&sequenced, settings) {
        let change = measure_change(&mut engine, &sequenced, &other, |engine, block| {
            move_macros(engine, block);
            if effects {
                move_effects(engine, block);
            }
        });
        change_pattern_max = change.maximum.max(change_pattern_max);
        pattern_hash = pattern_hash.rotate_left(1) ^ change.hash;
    }
    defmt::info!(
        "case={}-{} memory={} cycles_per_sample held={} held_max={} moving={} moving_max={} strikes={} strikes_max={} chords_max={} change_max={} change_moving_max={} modulated={} modulated_max={} modulated_chords_max={} change_modulated_max={} moving_effects_max={} arp_max={} change_effects_max={} change_arp_max={} hash={=u32:08x} pattern={} pattern_max={} change_pattern_max={} pattern_hash={=u32:08x}",
        exciter.name(),
        resonator.name(),
        place,
        held.average,
        held.maximum,
        moving.average,
        moving.maximum,
        strikes.average,
        strikes.maximum,
        chords.maximum,
        change_max[0],
        change_max[1],
        modulation.average,
        modulation.maximum,
        modulated_chords.maximum,
        change_max[2],
        moving_effects.maximum,
        arpeggio.maximum,
        change_max[3],
        change_arpeggio_max,
        hash,
        pattern.average,
        pattern.maximum,
        change_pattern_max,
        pattern_hash,
    );
    engine.set_patterns(None);
    engine
        .take_used_patterns()
        .expect("the engine had the patterns")
}

/// `patch` with another exciter and another resonator, every such pair. With `settings`
/// the choices that only one engine has are others too, also those of the engines that
/// leave: a detuned wavetable then fades to another bank meanwhile.
fn other_pairs(patch: &Patch, settings: bool) -> impl Iterator<Item = Patch> {
    let patch = *patch;
    ExciterEngine::ALL
        .into_iter()
        .filter(move |engine| *engine != patch.exciter.engine)
        .flat_map(move |exciter| {
            ResonatorEngine::ALL
                .into_iter()
                .filter(move |engine| *engine != patch.resonator.engine)
                .map(move |resonator| {
                    let mut other = patch;
                    other.exciter.engine = exciter;
                    other.resonator.engine = resonator;
                    if settings {
                        for id in engine_settings().filter(|id| id.spec().choice_count() > 0) {
                            other.set_param(id, id.spec().min);
                        }
                    }
                    other
                })
        })
}

/// Times the blocks in which `from`, when it has settled, fades to `to`.
fn measure_change(
    engine: &mut Engine<'_>,
    from: &Patch,
    to: &Patch,
    control: impl FnMut(&mut Engine<'_>, usize),
) -> Timing {
    engine.apply_patch(from);
    for _ in 0..FADE_BLOCKS {
        render(engine);
    }
    engine.apply_patch(to);
    measure(engine, FADE_BLOCKS, control)
}

/// `patch` with a route to every destination: a fast LFO to the macros and the
/// pitch, which keeps them all moving, and the envelope to the level.
fn modulated(patch: &Patch) -> Patch {
    let mut patch = *patch;
    // Around the middle, so that no end holds a macro still.
    patch.exciter.colour = 0.5;
    patch.exciter.shape = 0.5;
    patch.exciter.contour = 0.7;
    patch.resonator.brightness = 0.5;
    patch.resonator.damping = 0.4;
    patch.lfo.rate = 0.85;
    patch.lfo.wave = LfoWaveform::Triangle;
    patch.lfo.key_sync = false;
    patch.envelope.sustain = 0.8;
    for (slot, destination) in patch.modulation.iter_mut().zip(ModDestination::ALL) {
        *slot = ModSlot {
            enabled: true,
            source: if destination == ModDestination::Level {
                ModSource::Envelope
            } else {
                ModSource::Lfo
            },
            destination,
            amount: 0.4,
        };
    }
    patch
}

/// Sends every macro from one end of its range to the other, and back.
fn move_macros(engine: &mut Engine<'_>, block: usize) {
    let position = (block / 8 % 2) as f32;
    for id in [
        ParamId::ExciterColour,
        ParamId::ExciterShape,
        ParamId::ResonatorStructure,
        ParamId::ResonatorBrightness,
        ParamId::ResonatorDamping,
    ] {
        engine.set_param(id, position);
    }
}

/// Sends the knobs of the effects from one end of a range to the other, and
/// back.
fn move_effects(engine: &mut Engine<'_>, block: usize) {
    let position = 0.3 + 0.4 * (block / 8 % 2) as f32;
    for id in [
        ParamId::DelayTime,
        ParamId::DelayTone,
        ParamId::ReverbDecay,
        ParamId::ReverbTone,
    ] {
        engine.set_param(id, position);
    }
}

/// Cycles per sample, of all blocks and of the slowest, and a hash of the output.
#[derive(Clone, Copy)]
struct Timing {
    average: u32,
    maximum: u32,
    hash: u32,
}

/// Times `control` and the rendering of a block together.
fn measure(
    engine: &mut Engine<'_>,
    blocks: usize,
    mut control: impl FnMut(&mut Engine<'_>, usize),
) -> Timing {
    let mut total = 0_u64;
    let mut maximum = 0;
    let mut hash = 0x811c_9dc5;
    for block in 0..blocks {
        let start = DWT::cycle_count();
        control(engine, block);
        let frames = render(engine);
        let cycles = DWT::cycle_count().wrapping_sub(start);
        total += u64::from(cycles);
        maximum = maximum.max(cycles);
        for sample in frames {
            hash = (hash ^ sample.to_bits()).wrapping_mul(0x0100_0193);
        }
    }
    let samples = BLOCK_LENGTH as u32;
    Timing {
        average: (total / blocks as u64) as u32 / samples,
        maximum: maximum / samples,
        hash,
    }
}

fn render(engine: &mut Engine<'_>) -> [f32; 2 * BLOCK_LENGTH] {
    const {
        assert!(
            BLOCK_LENGTH == CONTROL_PERIOD,
            "one control update per block"
        )
    };
    let mut frames = [0.0; 2 * BLOCK_LENGTH];
    engine.process_interleaved(&mut frames, 2);
    black_box(frames)
}
