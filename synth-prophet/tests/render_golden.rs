//! Bit-exact render checksums of the engine for the worst-case patch and the
//! sequencers, against `tests/fixtures/render_golden/`.
//!
//! The engine's render may be restructured (phases, segments, executors), but
//! not its output: every case here must keep its checksum. Periods have
//! irregular lengths, so segment and period boundaries fall everywhere.

#[path = "support/executor.rs"]
mod executor;
#[path = "support/golden.rs"]
mod golden;

use synth_core::{
    ClockDivision, VOICE_PACKS,
    arp::{ArpMode, ArpParams},
    dsp::FilterOversampling,
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
};
use synth_prophet::rev2::{
    ControlMessage, GatedDestination, GatedSequencerMode, GatedStep, GlobalParam, LayerId,
    LayerMode, LayerParam, LayerPatch, LayerSequence, LayerTarget, ModDestination, ParamId, Patch,
    PolyLaneStep, PolyNote, PolyVelocity, SequencerMessage, SequencerTransportCommand,
    SequencerType, SynthEngineWithMemory, UnisonMode,
    stress::{OVERSAMPLING_MATRIX, Torture, TortureMode},
};

use executor::{Executor, Renderer};
use golden::{Golden, RenderHash};

type Engine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 2>;
type OneLayerEngine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 1>;

const SAMPLE_RATE: f32 = 48_000.0;
/// Period lengths in frames, used in turn: one frame, odd lengths, and
/// lengths longer and shorter than a segment.
const PERIODS: [usize; 7] = [256, 37, 512, 1, 128, 300, 64];
const TORTURE_PERIODS: u32 = 140;
const TORTURE_REAPPLY_PERIOD: u32 = 90;
const SEQUENCER_PERIODS: u32 = 160;

#[test]
fn torture_without_oversampling_is_unchanged() {
    torture_cases(FilterOversampling::Off, "torture-off", Executor::Serial);
}

#[test]
fn torture_at_x2_is_unchanged() {
    torture_cases(FilterOversampling::X2, "torture-x2", Executor::Serial);
}

#[test]
fn torture_at_x4_is_unchanged() {
    torture_cases(FilterOversampling::X4, "torture-x4", Executor::Serial);
}

#[test]
fn oversampling_matrix_is_covered() {
    assert_eq!(
        OVERSAMPLING_MATRIX,
        [
            FilterOversampling::Off,
            FilterOversampling::X2,
            FilterOversampling::X4
        ]
    );
}

#[test]
fn sequencer_renders_are_unchanged() {
    sequencer_cases(Executor::Serial);
}

/// The parallel executor's gate: Torture in every layer mode at every
/// oversampling value, on 1 to 4 threads and with slice caps from 16 to 512
/// frames, must match the serial checksums bit for bit.
#[cfg(feature = "render-phases")]
#[test]
fn parallel_torture_matches_the_serial_goldens() {
    if blessing() {
        return;
    }
    for exec in Executor::gate() {
        for (oversampling, group) in [
            (FilterOversampling::Off, "torture-off"),
            (FilterOversampling::X2, "torture-x2"),
            (FilterOversampling::X4, "torture-x4"),
        ] {
            torture_cases(oversampling, group, exec);
        }
    }
}

/// The same gate for the sequencers: poly, gated (every mode), arpeggiator
/// and MIDI clock, whose events cut segments.
#[cfg(feature = "render-phases")]
#[test]
fn parallel_sequencers_match_the_serial_goldens() {
    if blessing() {
        return;
    }
    for exec in Executor::gate() {
        sequencer_cases(exec);
    }
}

fn sequencer_cases(exec: Executor) {
    let mut golden = Golden::new("sequencers").labelled(exec.label());
    golden.record(
        "gated-slew-envelope-gating",
        gated_case(GatedSequencerMode::Normal, false, 2, exec),
    );
    golden.record(
        "gated-no-reset-with-arp",
        gated_case(GatedSequencerMode::NoReset, true, 2, exec),
    );
    golden.record(
        "gated-key-step-with-arp",
        gated_case(GatedSequencerMode::KeyStep, true, 2, exec),
    );
    golden.record(
        "gated-no-gate",
        gated_case(GatedSequencerMode::NoGate, false, 2, exec),
    );
    golden.record(
        "gated-key-step-mono-out",
        gated_case(GatedSequencerMode::KeyStep, false, 1, exec),
    );
    golden.record("poly-chords-sustain", poly_case(2, exec));
    golden.record("poly-chords-sustain-four-channels", poly_case(4, exec));
    for mode in ArpMode::ALL {
        golden.record(format!("arp-{mode:?}-glide"), arp_case(mode, exec));
    }
    golden.record("midi-clock-slave", midi_clock_case(exec));
    golden.record("one-layer-unison-gated", one_layer_unison_case(exec));
    golden.finish();
}

fn torture_cases(oversampling: FilterOversampling, group: &'static str, exec: Executor) {
    let mut golden = Golden::new(group).labelled(exec.label());
    for (name, torture) in [
        ("stack", Torture::for_build().with_mode(TortureMode::Stack)),
        (
            "normal",
            Torture::for_build().with_mode(TortureMode::Normal),
        ),
        ("split", Torture::for_build().with_mode(TortureMode::Split)),
        (
            "stack-arp",
            Torture::for_build()
                .with_mode(TortureMode::Stack)
                .with_arpeggiator(true),
        ),
    ] {
        golden.record(
            name,
            torture_run(&torture.with_oversampling(oversampling), exec),
        );
    }
    golden.finish();
}

fn torture_run(torture: &Torture, exec: Executor) -> RenderHash {
    let mut engine = exec.wrap(engine());
    engine.apply_patch_owned(torture.patch());
    let mut hash = RenderHash::new();
    for period in 0..8 {
        render(&mut engine, period, 2, &mut hash);
    }
    torture.setup(|message| engine.handle_control(message));
    for period in 0..TORTURE_PERIODS {
        if period == TORTURE_REAPPLY_PERIOD {
            engine.apply_patch_owned(torture.patch());
        }
        torture.motion(period, |message| engine.handle_control(message));
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// Layer A plays held notes under the gated sequencer (slew on tracks 2 and
/// 4); layer B plays the same notes without a sequencer. Keys are released
/// and pressed again during the run.
fn gated_case(mode: GatedSequencerMode, arp: bool, channels: usize, exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.sequence = gated_sequence(mode);
    layer.clock_divide = ClockDivision::Sixteenth;
    layer.bpm = 190.0;
    if arp {
        layer.arp = ArpParams {
            enabled: true,
            mode: ArpMode::UpDown,
            range: 2,
            ..ArpParams::default()
        };
    }
    let mut engine = exec.wrap(engine());
    engine.apply_patch_owned(Patch {
        layer_a: layer,
        layer_b: sequencer_layer(),
        mode: LayerMode::Stack,
        ..Patch::default()
    });
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, channels, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    let chord = [48, 55, 60, 67];
    for period in 0..SEQUENCER_PERIODS {
        match period % 40 {
            0 => {
                for (index, note) in chord.iter().enumerate() {
                    engine.note_on(note + (period / 40) as u8, 0.5 + 0.1 * index as f32);
                }
            }
            30 => {
                for note in chord {
                    engine.note_off(note + (period / 40) as u8);
                }
            }
            _ if mode == GatedSequencerMode::KeyStep && period % 5 == 0 => {
                engine.note_on(72 + (period % 7) as u8, 0.7);
                engine.note_off(72 + (period % 7) as u8);
            }
            _ => {}
        }
        render(&mut engine, period, channels, &mut hash);
    }
    hash
}

/// Layer A plays a chord sequence on its own; the sustain pedal and the
/// tempo change during the run.
fn poly_case(channels: usize, exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.sequence = poly_sequence();
    layer.clock_divide = ClockDivision::ThirtySecond;
    layer.bpm = 240.0;
    let mut engine = exec.wrap(engine());
    engine.apply_patch_owned(Patch {
        layer_a: layer,
        layer_b: sequencer_layer(),
        mode: LayerMode::Split,
        ..Patch::default()
    });
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, channels, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    for period in 0..SEQUENCER_PERIODS {
        if period % 25 == 0 {
            engine.sustain_pedal((period / 25) % 2 == 0);
        }
        if period == 70 {
            engine.handle_control(ControlMessage::SetParam {
                target: LayerTarget::Explicit(LayerId::A.into()),
                param: ParamId::Layer(LayerParam::Bpm).into(),
                value: 173.0,
            });
        }
        if period % 33 == 0 {
            engine.note_on(84, 0.8);
        }
        if period % 33 == 20 {
            engine.note_off(84);
        }
        render(&mut engine, period, channels, &mut hash);
    }
    hash
}

/// The arpeggiator with glide on one layer, keys changing under it.
fn arp_case(mode: ArpMode, exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.glide_enabled = true;
    layer.osc1.glide = 0.6;
    layer.osc2.glide = 0.6;
    layer.arp = ArpParams {
        enabled: true,
        mode,
        range: 2,
        repeats: 1,
        ..ArpParams::default()
    };
    let mut engine = exec.wrap(engine());
    engine.apply_patch_owned(Patch {
        layer_a: layer,
        mode: LayerMode::Normal,
        ..Patch::default()
    });
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    // Change the tempo and division while it runs.
    engine.set_tempo_bpm(240.0);
    engine.set_clock_division(ClockDivision::SixteenthTriplet);
    for period in 0..SEQUENCER_PERIODS {
        match period % 80 {
            0 => {
                engine.note_on(50, 0.8);
                engine.note_on(57, 0.6);
            }
            9 => engine.note_on(62 + (period / 80) as u8, 0.9),
            60 => engine.note_off(57),
            75 => {
                engine.note_off(50);
                engine.note_off(62 + (period / 80) as u8);
            }
            _ => {}
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// Both layers follow an external MIDI clock at 140 bpm: the gated sequencer
/// on A, the arpeggiator on B.
fn midi_clock_case(exec: Executor) -> RenderHash {
    let mut gated = sequencer_layer();
    gated.sequence = gated_sequence(GatedSequencerMode::Normal);
    gated.clock_divide = ClockDivision::Eighth;
    let mut arp = sequencer_layer();
    arp.arp = ArpParams {
        enabled: true,
        mode: ArpMode::Up,
        range: 2,
        ..ArpParams::default()
    };
    arp.clock_divide = ClockDivision::Sixteenth;
    // MIDI Start starts the sequencer, and a polyphonic one (the default)
    // would take the layer over from the arpeggiator.
    arp.sequence.sequencer_type = SequencerType::Gated;
    let mut engine = exec.wrap(engine());
    engine.apply_patch_owned(Patch {
        layer_a: gated,
        layer_b: arp,
        mode: LayerMode::Stack,
        ..Patch::default()
    });
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
    engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Start));
    for note in [45, 52, 57] {
        engine.note_on(note, 0.75);
    }
    // 24 clocks per quarter note at 140 bpm.
    let tick_micros = 60_000_000 / (140 * 24);
    let mut elapsed_frames = 0u64;
    let mut next_tick = 0u64;
    for period in 0..SEQUENCER_PERIODS {
        let now_micros = elapsed_frames * 1_000_000 / SAMPLE_RATE as u64;
        while next_tick <= now_micros {
            engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: next_tick,
                },
            ));
            next_tick += tick_micros;
        }
        elapsed_frames += PERIODS[period as usize % PERIODS.len()] as u64;
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// A one-layer engine (the Daisy shape) in unison under the gated sequencer.
fn one_layer_unison_case(exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.unison_enabled = true;
    layer.unison_mode = UnisonMode::V6;
    layer.unison_detune = 4.0;
    layer.sequence = gated_sequence(GatedSequencerMode::Normal);
    layer.clock_divide = ClockDivision::Sixteenth;
    layer.bpm = 200.0;
    let mut engine = exec
        .wrap(OneLayerEngine::new_with_effects_memory(SAMPLE_RATE, vec![0.0; 48_000 * 2]).unwrap());
    engine.apply_patch_owned(Patch {
        layer_a: layer,
        mode: LayerMode::Normal,
        ..Patch::default()
    });
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    for period in 0..SEQUENCER_PERIODS {
        match period % 36 {
            0 => engine.note_on(43 + (period / 36) as u8, 0.8),
            12 => engine.note_on(50, 0.6),
            24 => {
                engine.note_off(50);
                engine.note_off(43 + (period / 36) as u8);
            }
            _ => {}
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

fn engine() -> Engine {
    Engine::new_with_effects_memory(SAMPLE_RATE, vec![0.0; 48_000 * 4]).unwrap()
}

fn render<const LAYERS: usize>(
    engine: &mut Renderer<SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, LAYERS>>,
    period: u32,
    channels: usize,
    hash: &mut RenderHash,
) {
    let frames = PERIODS[period as usize % PERIODS.len()];
    let mut buffer = vec![0.0f32; frames * channels];
    engine.process_interleaved(&mut buffer, channels);
    hash.add(&buffer);
}

#[cfg(feature = "render-phases")]
fn blessing() -> bool {
    std::env::var_os(golden::BLESS_VAR).is_some()
}

fn start_transport<const LAYERS: usize>(
    engine: &mut SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, LAYERS>,
    layer: LayerId,
) {
    engine.handle_control(SequencerMessage::SetSequencerTransport {
        target: LayerTarget::Explicit(layer.into()),
        command: SequencerTransportCommand::Start,
    });
}

/// Short envelopes, a resonant filter and an effect, so that every event and
/// every gated value is audible in the output.
fn sequencer_layer() -> LayerPatch {
    let mut patch = LayerPatch::default();
    patch.osc2.enabled = true;
    patch.filter.cutoff = 1_800.0;
    patch.filter.resonance = 0.6;
    patch.effects.enabled = true;
    patch.effects.mix = 0.3;
    patch.validate();
    patch
}

fn gated_sequence(mode: GatedSequencerMode) -> LayerSequence {
    let mut sequence = LayerSequence {
        sequencer_type: SequencerType::Gated,
        gated_mode: mode,
        gated_length: 16,
        ..LayerSequence::default()
    };
    let destinations = [
        GatedDestination::Modulation(ModDestination::FilterCutoff),
        GatedDestination::Slew,
        GatedDestination::Modulation(ModDestination::OscAllFrequency),
        GatedDestination::Slew,
    ];
    for (track_index, track) in sequence.gated.tracks.iter_mut().enumerate() {
        track.destination = destinations[track_index];
        for (step_index, step) in track.steps.iter_mut().enumerate() {
            *step = if track_index % 2 == 1 {
                GatedStep::Value(30 + (step_index as u8 * 7) % 90)
            } else if step_index % 5 == 4 {
                GatedStep::Rest
            } else {
                GatedStep::Value(((step_index * 41 + track_index * 13) % 120) as u8)
            };
        }
    }
    sequence
}

fn poly_sequence() -> LayerSequence {
    let mut sequence = LayerSequence {
        sequencer_type: SequencerType::Polyphonic,
        poly_length: 12,
        ..LayerSequence::default()
    };
    for (step_index, step) in sequence.poly.steps.iter_mut().enumerate().take(12) {
        for (lane, slot) in step.lanes.iter_mut().enumerate() {
            *slot = if (step_index + lane) % 4 == 3 {
                PolyLaneStep::default()
            } else {
                PolyLaneStep {
                    note: PolyNote::Note(40 + ((step_index * 7 + lane * 5) % 36) as u8),
                    velocity: PolyVelocity::Velocity(70 + ((step_index + lane) % 5) as u8 * 10),
                }
            };
        }
    }
    sequence
}
