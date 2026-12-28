//! The worst-case patch ("Torture") and the one-option sweep that chooses it.
//!
//! Benchmarks and validation need a sound that uses every part of the engine
//! at once, so that "does this build keep up" has one number. [`Torture`]
//! builds that patch in code, from parameter ids and patch fields, so it
//! follows the engine when parameters change. It is deterministic: it starts
//! from [`Patch::default`] and the oscillator seeds are fixed by the engine.
//!
//! A host runs it like this:
//!
//! ```ignore
//! let torture = Torture::for_build();
//! engine.apply_patch_with_patterns(torture.patch(), patterns());
//! torture.setup(|message| engine.handle_control(message));
//! for period in 0.. {
//!     if period != 0 && period % Torture::REAPPLY_PERIODS == 0 {
//!         engine.apply_patch_with_patterns(torture.patch(), patterns());
//!     }
//!     torture.motion(period, |message| engine.handle_control(message));
//!     engine.process_interleaved(&mut buffer, 2);
//! }
//! ```
//!
//! [`Torture::for_build`] picks the option that is expected to cost most among
//! those compiled in. That expectation is a guess ([`FILTER_COST_RANK`],
//! [`REVERB_COST_RANK`]) until the sweep ([`for_each_sweep_setting`]) has been
//! run on the device; replace the ranks with its result.

use noctum_core::{
    ClockDivision,
    arp::ArpMode,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType, LfoWaveform, Waveform},
    sequencer::{
        NoteStep, ParamSettings, ParamStep, ParamTarget, PatternEdit, PatternLoop, Percent,
        RowSettings, pattern::MAX_REPEATS,
    },
};

use crate::instrument::{
    AmpParam, AuxEnvParam, ControlMessage, DedicatedModSource, EffectParams, EffectType, EnvId,
    EnvParam, FilterParam, GlobalParam, LayerId, LayerMode, LayerPatch, LayerSequence, LayerTarget,
    LfoParam, LfoParams, LfoSlot, ModDestination, ModRoute, ModSource, OscParam, OscSlot, ParamId,
    Patch, PolyLaneStep, PolyNote, PolyVelocity, ProgramPatterns, ReverbAlgorithm, SequencerType,
    SourceEngineKind, TransportCommand, VoiceParam,
    sequencer::convert::write_patterns,
    sequencer::model::{
        GATED_STEP_COUNT, GatedDestination, GatedSequencerMode, GatedStep, POLY_LANE_COUNT,
        POLY_STEP_COUNT,
    },
};

/// Filter models from the one expected to cost most to the one expected to
/// cost least. A guess until the sweep has been run on the device.
pub const FILTER_COST_RANK: [FilterType; 5] = [
    FilterType::OtaCascade,
    FilterType::TransistorLadder,
    FilterType::CascadedTptSvf,
    FilterType::StateVariable,
    FilterType::OtaLite,
];

/// Reverbs from the one expected to cost most to the one expected to cost
/// least. A guess until the sweep has been run on the device.
pub const REVERB_COST_RANK: [ReverbAlgorithm; 8] = [
    ReverbAlgorithm::Convolution,
    ReverbAlgorithm::Fdn16,
    ReverbAlgorithm::Hall,
    ReverbAlgorithm::Spring,
    ReverbAlgorithm::Plate,
    ReverbAlgorithm::Fdn8,
    ReverbAlgorithm::Fdn4,
    ReverbAlgorithm::Schroeder,
];

/// The oversampling values every benchmark covers. `Auto` is the same as `X4`
/// at 48 kHz and is checked separately.
pub const OVERSAMPLING_MATRIX: [FilterOversampling; 3] = [
    FilterOversampling::Off,
    FilterOversampling::X2,
    FilterOversampling::X4,
];

/// How the layers are used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TortureMode {
    /// Two layers on every key: eight voices each, sixteen sounding.
    Stack,
    /// One layer with sixteen voices.
    Normal,
    /// Two layers split at middle C, eight voices each.
    Split,
}

/// What the worst case is made of, where the build offers a choice.
#[derive(Clone, Copy, Debug)]
pub struct Torture {
    pub mode: TortureMode,
    pub filter: FilterType,
    pub reverb: ReverbAlgorithm,
    /// Effect of layer A and of layer B.
    pub effects: [EffectType; 2],
    pub oversampling: FilterOversampling,
    /// `None` keeps the engine's own choice.
    pub source_engine: Option<SourceEngineKind>,
    pub blep: Option<BandlimitingMethod>,
    /// Adds the arpeggiator to the held-note layer. It is a mono voice source,
    /// so it lowers the voice count; it is a variant, not part of the default.
    pub arpeggiator: bool,
}

/// Notes of the six rows of [`fill_test_patterns`], for layer A and layer B.
const PATTERN_NOTES: [[u8; POLY_LANE_COUNT]; 2] =
    [[36, 48, 55, 60, 64, 67], [40, 52, 59, 72, 76, 79]];

const STACK_NOTES: [u8; 8] = [40, 47, 52, 57, 64, 69, 76, 81];
const NORMAL_NOTES: [u8; 16] = [
    36, 43, 48, 52, 55, 59, 60, 64, 67, 71, 72, 76, 79, 83, 84, 88,
];
const SPLIT_NOTES: [u8; 16] = [
    36, 40, 43, 47, 50, 53, 55, 58, 60, 64, 67, 71, 72, 76, 79, 84,
];
const SPLIT_POINT: u8 = 60;

/// What the steps of [`fill_test_patterns`] do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestSteps {
    /// The rows run without a note, which leaves the cost of the sequencer.
    Silent,
    /// Every step plays a note.
    Notes,
    /// Every step plays its note as often as it can, and slides into it.
    Repeats,
    /// Parameter rows, whose values glide all the time.
    Glides,
}

impl TestSteps {
    /// Whether the steps play notes. Without any, held notes make the sound.
    pub fn play_notes(self) -> bool {
        matches!(self, Self::Notes | Self::Repeats)
    }
}

/// What the parameter rows of [`TestSteps::Glides`] move: a parameter of every
/// kind that takes work when it changes.
const GLIDE_DESTINATIONS: [ModDestination; PATTERN_NOTES[0].len()] = [
    ModDestination::OscAllFrequency,
    ModDestination::FilterCutoff,
    ModDestination::FilterResonance,
    ModDestination::OscAllShapeMod,
    ModDestination::LfoAllFrequency,
    ModDestination::EnvAllAmount,
];

/// Fills both layers' patterns with as much as a polyphonic sequence of the
/// Rev2 holds: six rows of 64 steps.
pub fn fill_test_patterns(patterns: &mut ProgramPatterns, steps: TestSteps) {
    for (layer, notes) in [LayerId::A, LayerId::B].into_iter().zip(PATTERN_NOTES) {
        let pattern = patterns.layer_mut(layer).selected_mut();
        pattern.rows.clear();
        for (row, note) in notes.into_iter().enumerate() {
            let settings = if steps == TestSteps::Glides {
                RowSettings::for_param(ParamSettings {
                    target: ParamTarget::Destination(GLIDE_DESTINATIONS[row].into()),
                    amount: Percent::from_percent(40.0),
                    glide: Percent::from_percent(40.0),
                })
            } else {
                RowSettings::for_note(note)
            };
            pattern.apply(PatternEdit::InsertRow {
                row: row as u8,
                settings: RowSettings {
                    step_count: POLY_STEP_COUNT as u8,
                    ..settings
                },
            });
            for step in 0..POLY_STEP_COUNT {
                if steps == TestSteps::Glides {
                    pattern.apply(PatternEdit::SetParamStep {
                        row: row as u8,
                        step: step as u8,
                        value: ParamStep {
                            on: true,
                            glide: true,
                            value: Percent::from_percent(
                                ((step * 37 + row * 23) % 201) as f32 - 100.0,
                            ),
                            ..ParamStep::default()
                        },
                    });
                    continue;
                }
                pattern.apply(PatternEdit::SetNoteStep {
                    row: row as u8,
                    step: step as u8,
                    value: NoteStep {
                        on: steps.play_notes(),
                        slide: steps == TestSteps::Repeats,
                        repeats: if steps == TestSteps::Repeats {
                            MAX_REPEATS
                        } else {
                            1
                        },
                        velocity: 40 + (step + 11 * row) as u8 % 88,
                        ..NoteStep::default()
                    },
                });
            }
        }
        pattern.apply(PatternEdit::SetLoop(PatternLoop {
            restart_rows: false,
            ..PatternLoop::default()
        }));
    }
}

impl Torture {
    /// Patch re-applications per run, in periods: a patch apply every few
    /// seconds runs the topology change and its fade.
    pub const REAPPLY_PERIODS: u32 = 400;

    /// The most expensive choices expected among those this build compiles in.
    pub fn for_build() -> Self {
        let filter = FILTER_COST_RANK
            .into_iter()
            .find(|filter| filter.is_compiled())
            .unwrap_or_default();
        let reverb = REVERB_COST_RANK
            .into_iter()
            .find(|reverb| reverb.or_available() == *reverb)
            .unwrap_or_default();
        Self {
            mode: TortureMode::Stack,
            filter,
            reverb,
            effects: [EffectType::Reverb, EffectType::Reverb],
            oversampling: FilterOversampling::Off,
            source_engine: None,
            blep: None,
            arpeggiator: false,
        }
    }

    pub fn with_mode(mut self, mode: TortureMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_oversampling(mut self, oversampling: FilterOversampling) -> Self {
        self.oversampling = oversampling;
        self
    }

    pub fn with_arpeggiator(mut self, arpeggiator: bool) -> Self {
        self.arpeggiator = arpeggiator;
        self
    }

    pub fn with_filter(mut self, filter: FilterType) -> Self {
        self.filter = filter;
        self
    }

    /// The notes held for the whole run: as many as there are voices.
    pub fn notes(&self) -> &'static [u8] {
        match self.mode {
            TortureMode::Stack => &STACK_NOTES,
            TortureMode::Normal => &NORMAL_NOTES,
            TortureMode::Split => &SPLIT_NOTES,
        }
    }

    /// The patch. Apply it first with the patterns of [`Self::write_patterns`],
    /// then call [`Self::setup`].
    pub fn patch(&self) -> Patch {
        let roles = self.roles();
        let mut patch = Patch {
            layer_a: torture_layer(roles[0], self.effects[0]),
            layer_b: torture_layer(roles[1], self.effects[1]),
            mode: match self.mode {
                TortureMode::Stack => LayerMode::Stack,
                TortureMode::Normal => LayerMode::Normal,
                TortureMode::Split => LayerMode::Split,
            },
            ..Patch::default()
        };
        patch.split_point = SPLIT_POINT;
        patch
    }

    /// Fills `patterns` with those that go with [`Self::patch`].
    pub fn write_patterns(&self, patterns: &mut ProgramPatterns) {
        for (layer, role) in [LayerId::A, LayerId::B].into_iter().zip(self.roles()) {
            write_patterns(
                &role.sequence(),
                role.clock_divide(),
                patterns.layer_mut(layer),
            );
        }
    }

    /// The device-wide choices, the sequencer transport and the held notes.
    /// Send after the patch has been applied and the topology change has had
    /// a few periods to finish.
    pub fn setup(&self, mut send: impl FnMut(ControlMessage)) {
        send(GlobalParam::FilterType(self.filter).into());
        send(GlobalParam::FilterOversampling(self.oversampling).into());
        send(GlobalParam::ReverbAlgorithm(self.reverb).into());
        if let Some(kind) = self.source_engine {
            send(GlobalParam::SourceEngine(kind).into());
        }
        if let Some(method) = self.blep {
            send(GlobalParam::BlepMethod(method).into());
        }
        for layer in [LayerId::A, LayerId::B] {
            send(ControlMessage::RunSequencer {
                target: LayerTarget::Explicit(layer.into()),
                command: TransportCommand::Start,
            });
        }
        for (index, note) in self.notes().iter().enumerate() {
            send(ControlMessage::NoteOn {
                note: *note,
                velocity: 0.6 + 0.05 * (index % 8) as f32,
            });
        }
    }

    /// The controller traffic of one period: wheels, pressure, cutoff,
    /// resonance and effect sweeps, a retriggered note and the sustain pedal.
    pub fn motion(&self, period: u32, mut send: impl FnMut(ControlMessage)) {
        send(ControlMessage::ModWheel {
            value: triangle(period, 96),
        });
        send(ControlMessage::PitchBend {
            value: 0.6 * triangle(period, 64) - 0.3,
        });
        send(ControlMessage::Pressure {
            value: triangle(period, 40),
        });
        for layer in [LayerId::A, LayerId::B] {
            let target = LayerTarget::Explicit(layer.into());
            let shift = if layer == LayerId::A { 0 } else { 17 };
            send(ControlMessage::SetParam {
                target,
                param: ParamId::Filter(FilterParam::Cutoff).into(),
                value: 600.0 + 5_400.0 * triangle(period + shift, 120),
            });
            send(ControlMessage::SetParam {
                target,
                param: ParamId::Filter(FilterParam::Resonance).into(),
                value: 0.85 + 0.12 * triangle(period + shift, 50),
            });
            send(ControlMessage::SetParam {
                target,
                param: ParamId::Effect(crate::instrument::EffectParam::Mix).into(),
                value: 0.5 + 0.4 * triangle(period + shift, 200),
            });
        }
        let notes = self.notes();
        if period.is_multiple_of(8) {
            let note = notes[(period / 8) as usize % notes.len()];
            send(ControlMessage::NoteOff { note });
            send(ControlMessage::NoteOn {
                note,
                velocity: 0.9,
            });
        }
        if period.is_multiple_of(16) {
            send(ControlMessage::SustainPedal {
                pressed: (period / 16).is_multiple_of(2),
            });
        }
    }

    /// What layer A and layer B do.
    fn roles(&self) -> [Role; 2] {
        // The layers split the work: one plays held notes under a gate row, the
        // other plays notes by itself. A single layer (Normal) plays the held
        // notes, since sixteen voices are the worst case.
        let held = Role::GatedHeld {
            arp: self.arpeggiator,
        };
        match self.mode {
            TortureMode::Stack => [Role::Notes, held],
            TortureMode::Normal | TortureMode::Split => [held, Role::Notes],
        }
    }
}

/// A triangle from 0 to 1 and back, `length` periods long. Integer-only so the
/// instrument crate needs no math library.
fn triangle(step: u32, length: u32) -> f32 {
    let position = step % length;
    let half = length / 2;
    if position < half {
        position as f32 / half as f32
    } else {
        (length - position) as f32 / half as f32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// The pattern plays chords by itself, with a release long enough that the
    /// voices pile up and are stolen.
    Notes,
    /// The pattern moves parameters, with glides, and gates the held notes, with
    /// the arpeggiator on top if asked (it plays one note at a time).
    GatedHeld { arp: bool },
}

impl Role {
    /// Dense events stress the sample-exact event path.
    fn clock_divide(self) -> ClockDivision {
        match self {
            Self::Notes => ClockDivision::ThirtySecond,
            Self::GatedHeld { .. } => ClockDivision::Sixteenth,
        }
    }

    fn sequence(self) -> LayerSequence {
        match self {
            Self::Notes => poly_sequence(),
            Self::GatedHeld { arp } => gated_sequence(arp),
        }
    }
}

fn top(patch: &mut LayerPatch, id: ParamId) {
    patch.set_param(id, id.spec().max);
}

fn fraction(patch: &mut LayerPatch, id: ParamId, fraction: f32) {
    let spec = id.spec();
    patch.set_param(id, spec.min + (spec.max - spec.min) * fraction);
}

fn torture_layer(role: Role, effect: EffectType) -> LayerPatch {
    let mut patch = LayerPatch::default();
    let a = role == Role::Notes;
    let arp = matches!(role, Role::GatedHeld { arp: true });

    // Oscillators: both on, hard sync, sub, noise, slop, glide, detune.
    patch.osc1.enabled = true;
    patch.osc1.waveform = if a { Waveform::Pulse } else { Waveform::SawTri } as u8;
    patch.osc2.enabled = true;
    patch.osc2.waveform = if a { Waveform::Saw } else { Waveform::Triangle } as u8;
    patch.osc1.glide = 1.0;
    patch.osc2.glide = 1.0;
    patch.osc_mix = 0.5;
    patch.sub_osc_level = 0.5;
    patch.noise_level = 0.3;
    patch.hard_sync = true;
    patch.osc_slop = 1.0;
    fraction(
        &mut patch,
        ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune),
        0.6,
    );
    top(&mut patch, ParamId::Voice(VoiceParam::AnalogDrift));
    patch.glide_enabled = true;

    // Filter: four poles, near self-oscillation, every modulation depth up.
    patch.set_param(ParamId::Filter(FilterParam::Cutoff), 1_200.0);
    fraction(&mut patch, ParamId::Filter(FilterParam::Resonance), 0.95);
    top(&mut patch, ParamId::Filter(FilterParam::Poles));
    top(&mut patch, ParamId::Filter(FilterParam::KeyTrack));
    fraction(&mut patch, ParamId::Filter(FilterParam::AudioMod), 0.8);
    top(&mut patch, ParamId::Env(EnvId::Filter, EnvParam::Amount));
    top(&mut patch, ParamId::Env(EnvId::Filter, EnvParam::Velocity));

    // Envelopes: short and sustained enough that voices retrigger and steal.
    for id in [EnvId::Filter, EnvId::Amp, EnvId::Aux] {
        patch.set_param(ParamId::Env(id, EnvParam::Delay), 0.0);
        fraction(&mut patch, ParamId::Env(id, EnvParam::Attack), 0.0);
        fraction(&mut patch, ParamId::Env(id, EnvParam::Decay), 0.1);
        fraction(&mut patch, ParamId::Env(id, EnvParam::Sustain), 0.6);
        fraction(&mut patch, ParamId::Env(id, EnvParam::Release), 0.05);
    }

    // Amplifier and pan.
    top(&mut patch, ParamId::Amp(AmpParam::Drive));
    top(&mut patch, ParamId::Amp(AmpParam::PanSpread));

    // Four LFOs: different waveforms, one clock-synced, one without key sync.
    let lfo_destinations = [
        ModDestination::Osc1Frequency,
        ModDestination::Osc2Frequency,
        ModDestination::NoiseLevel,
        ModDestination::SubOscLevel,
    ];
    let lfo_waveforms = [
        LfoWaveform::Triangle,
        LfoWaveform::Saw,
        LfoWaveform::Square,
        LfoWaveform::SampleAndHold,
    ];
    for (index, slot) in LfoSlot::ALL.into_iter().enumerate() {
        patch.lfos[slot.index()] = LfoParams {
            rate_hz: [8.0, 11.0, 13.0, 17.0][index],
            depth: 1.0,
            waveform: lfo_waveforms[index],
            destination: lfo_destinations[index],
            clock_sync: index == 3,
            key_sync: index != 2,
            ..LfoParams::default()
        };
        top(&mut patch, ParamId::Lfo(slot, LfoParam::Depth));
    }

    // The auxiliary envelope loops onto the filter's audio-rate input.
    patch.aux_envelope.destination = ModDestination::FilterAudioMod;
    patch.aux_envelope.repeat = true;
    patch.set_param(ParamId::Env(EnvId::Aux, EnvParam::Amount), 0.5);
    patch.set_param(ParamId::AuxEnv(AuxEnvParam::Loop), 1.0);

    // All eight free routes and the five dedicated ones. Besides audio
    // destinations, they move every voice's envelope times (once per note
    // and every tick) and every LFO's rate, as the heaviest factory programs
    // do: those take the per-voice parameter and LFO-rate paths.
    for (index, (source, destination, amount)) in [
        (ModSource::Lfo1, ModDestination::Osc1ShapeMod, 0.5),
        (ModSource::Lfo2, ModDestination::Osc2ShapeMod, 0.5),
        (ModSource::Lfo3, ModDestination::FilterCutoff, 0.6),
        (ModSource::Lfo4, ModDestination::FilterResonance, 0.3),
        (ModSource::Env3, ModDestination::EnvAllDecay, 0.3),
        (ModSource::Seq1, ModDestination::Osc1Frequency, 0.1),
        (ModSource::Velocity, ModDestination::EnvAllAttack, 0.5),
        (ModSource::NoteNumber, ModDestination::LfoAllFrequency, -0.2),
    ]
    .into_iter()
    .enumerate()
    {
        patch
            .mod_matrix
            .set(ModRoute::Free(index), true, source, destination, amount);
    }
    for (source, destination) in [
        (DedicatedModSource::ModWheel, ModDestination::Vca),
        (DedicatedModSource::Pressure, ModDestination::OscMix),
        (DedicatedModSource::Breath, ModDestination::NoiseLevel),
        (DedicatedModSource::Velocity, ModDestination::Pan),
        (DedicatedModSource::Footswitch, ModDestination::FxMix),
    ] {
        patch.mod_matrix.set(
            ModRoute::Dedicated(source),
            true,
            source.source(),
            destination,
            0.25,
        );
    }

    // Effect: clock-synced, most of the signal wet.
    patch.effects = EffectParams {
        enabled: true,
        effect_type: effect,
        mix: 0.7,
        clock_sync: true,
        param1: 0.8,
        param2: 0.6,
    };

    patch.bpm = 300.0;
    patch.clock_divide = role.clock_divide();
    patch.program_volume = 1.0;
    if a {
        // Long releases: the voices of earlier steps are still sounding.
        fraction(&mut patch, ParamId::Env(EnvId::Amp, EnvParam::Release), 0.4);
    } else {
        patch.arp.enabled = arp;
        patch.arp.mode = ArpMode::UpDown;
        patch.arp.range = 3;
        patch.arp.repeats = 2;
        patch.arp.beat_sync = true;
    }
    patch.validate();
    patch
}

fn poly_sequence() -> LayerSequence {
    let mut sequence = LayerSequence {
        sequencer_type: SequencerType::Polyphonic,
        poly_length: 16,
        ..LayerSequence::default()
    };
    for (step_index, step) in sequence.poly.steps.iter_mut().enumerate().take(16) {
        for (lane, slot) in step.lanes.iter_mut().enumerate().take(POLY_LANE_COUNT) {
            *slot = PolyLaneStep {
                note: PolyNote::Note(36 + ((step_index * 5 + lane * 7) % 48) as u8),
                velocity: PolyVelocity::Velocity(80 + ((step_index + lane) % 4) as u8 * 10),
            };
        }
    }
    sequence
}

fn gated_sequence(arp: bool) -> LayerSequence {
    let mut sequence = LayerSequence {
        sequencer_type: SequencerType::Gated,
        gated_mode: if arp {
            // The arpeggiator stops the modes that follow the clock.
            GatedSequencerMode::KeyStep
        } else {
            // `motion` plays a note again all the time, which must not hold the
            // sequence at its first steps.
            GatedSequencerMode::NoReset
        },
        gated_length: GATED_STEP_COUNT as u8,
        ..LayerSequence::default()
    };
    let destinations = [
        GatedDestination::Modulation(ModDestination::FilterCutoff),
        GatedDestination::Slew,
        // Every LFO's depth, slewed: a new value every tick.
        GatedDestination::Modulation(ModDestination::LfoAllAmount),
        GatedDestination::Slew,
    ];
    for (track_index, track) in sequence.gated.tracks.iter_mut().enumerate() {
        track.destination = destinations[track_index];
        for (step_index, step) in track.steps.iter_mut().enumerate() {
            *step = if track_index % 2 == 1 {
                // Slew tracks: a time for every step.
                GatedStep::Value(40 + (step_index as u8 * 5) % 80)
            } else {
                GatedStep::Value(((step_index * 37 + track_index * 11) % 126) as u8)
            };
        }
    }
    sequence
}

/// One option of the engine, changed alone against [`sweep_baseline`] to rank
/// the options by cost.
#[derive(Clone, Copy, Debug)]
pub enum SweepSetting {
    Filter(FilterType),
    Effect(EffectType),
    Reverb(ReverbAlgorithm),
    Waveform(Waveform),
    Source(&'static str, SourceEngineKind),
    Blep(BandlimitingMethod),
    Oversampling(FilterOversampling),
}

impl SweepSetting {
    /// A short name for reports, unique within the sweep.
    pub fn name(self) -> &'static str {
        match self {
            Self::Filter(filter) => filter.name(),
            Self::Effect(effect) => effect.name(),
            Self::Reverb(reverb) => reverb.name(),
            Self::Waveform(Waveform::Saw) => "Waveform Saw",
            Self::Waveform(Waveform::SawTri) => "Waveform SawTri",
            Self::Waveform(Waveform::Triangle) => "Waveform Triangle",
            Self::Waveform(Waveform::Pulse) => "Waveform Pulse",
            Self::Source(name, _) => name,
            Self::Blep(BandlimitingMethod::PolyBlep) => "BLEP polyBLEP",
            Self::Blep(BandlimitingMethod::Blep) => "BLEP table",
            Self::Oversampling(FilterOversampling::Off) => "Oversampling Off",
            Self::Oversampling(FilterOversampling::Auto) => "Oversampling Auto",
            Self::Oversampling(FilterOversampling::X2) => "Oversampling x2",
            Self::Oversampling(FilterOversampling::X4) => "Oversampling x4",
        }
    }

    /// The kind of option, for grouping a report.
    pub fn group(self) -> &'static str {
        match self {
            Self::Filter(_) => "filter",
            Self::Effect(_) => "effect",
            Self::Reverb(_) => "reverb",
            Self::Waveform(_) => "waveform",
            Self::Source(..) => "source engine",
            Self::Blep(_) => "bandlimiting",
            Self::Oversampling(_) => "oversampling",
        }
    }

    /// Applies the option to the baseline: patch fields now, device-wide
    /// choices through `send`.
    pub fn apply(self, patch: &mut Patch, mut send: impl FnMut(ControlMessage)) {
        match self {
            Self::Filter(filter) => send(GlobalParam::FilterType(filter).into()),
            Self::Effect(effect) => {
                patch.layer_a.effects.enabled = true;
                patch.layer_a.effects.effect_type = effect;
                patch.layer_a.effects.mix = 0.5;
            }
            Self::Reverb(reverb) => {
                patch.layer_a.effects.enabled = true;
                patch.layer_a.effects.effect_type = EffectType::Reverb;
                patch.layer_a.effects.mix = 0.5;
                send(GlobalParam::ReverbAlgorithm(reverb).into());
            }
            Self::Waveform(waveform) => {
                patch.layer_a.osc1.waveform = waveform as u8;
                patch.layer_a.osc2.waveform = waveform as u8;
            }
            Self::Source(_, kind) => send(GlobalParam::SourceEngine(kind).into()),
            Self::Blep(method) => send(GlobalParam::BlepMethod(method).into()),
            Self::Oversampling(value) => send(GlobalParam::FilterOversampling(value).into()),
        }
    }
}

/// The patch every sweep option is applied to: one layer, sixteen voices,
/// two saw oscillators, a four-pole filter, no effect, oversampling Off.
pub fn sweep_baseline() -> Patch {
    let mut layer = LayerPatch::default();
    layer.osc1.enabled = true;
    layer.osc2.enabled = true;
    layer.osc_mix = 0.5;
    layer.set_param(ParamId::Filter(FilterParam::Cutoff), 1_200.0);
    fraction(&mut layer, ParamId::Filter(FilterParam::Resonance), 0.5);
    layer.program_volume = 1.0;
    layer.validate();
    Patch {
        layer_a: layer,
        ..Patch::default()
    }
}

/// The notes the sweep holds: sixteen, one per voice.
pub fn sweep_notes() -> &'static [u8] {
    &NORMAL_NOTES
}

/// Calls `f` for every option this build can run, once each. The baseline's
/// own value of each option is included, so the report has a reference row.
pub fn for_each_sweep_setting(mut f: impl FnMut(SweepSetting)) {
    for filter in FilterType::ALL {
        if filter.is_compiled() && filter != FilterType::PassThrough {
            f(SweepSetting::Filter(filter));
        }
    }
    for effect in EffectType::ALL {
        f(SweepSetting::Effect(effect));
    }
    for reverb in ReverbAlgorithm::ALL {
        if reverb.or_available() == reverb {
            f(SweepSetting::Reverb(reverb));
        }
    }
    for waveform in [
        Waveform::Saw,
        Waveform::SawTri,
        Waveform::Triangle,
        Waveform::Pulse,
    ] {
        f(SweepSetting::Waveform(waveform));
    }
    for (name, kind) in SourceEngineKind::ALL {
        f(SweepSetting::Source(name, *kind));
    }
    for method in [BandlimitingMethod::PolyBlep, BandlimitingMethod::Blep] {
        f(SweepSetting::Blep(method));
    }
    for value in OVERSAMPLING_MATRIX {
        f(SweepSetting::Oversampling(value));
    }
    f(SweepSetting::Oversampling(FilterOversampling::Auto));
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::instrument::SynthEngineWithMemory;
    use noctum_core::VOICE_PACKS;

    type Engine = SynthEngineWithMemory<std::vec::Vec<f32>, VOICE_PACKS, 2>;

    const PERIOD: usize = 256;

    fn engine() -> Engine {
        Engine::new_with_effects_memory(48_000.0, std::vec![0.0; 48_000 * 4]).unwrap()
    }

    /// Plays the run; returns a checksum of the output and the largest voice
    /// count seen after warm-up. The output must be finite throughout.
    fn run(torture: &Torture, periods: u32) -> (u64, usize) {
        let mut engine = engine();
        let mut buffer = std::vec![0.0f32; PERIOD * 2];
        engine.apply_patch_owned(torture.patch());
        // The topology change fades in over a few periods.
        for _ in 0..8 {
            engine.process_interleaved(&mut buffer, 2);
        }
        torture.setup(|message| engine.handle_control(message));
        let mut checksum = 0u64;
        let mut most_voices = 0;
        for period in 0..periods {
            if period != 0 && period % Torture::REAPPLY_PERIODS == 0 {
                engine.apply_patch_owned(torture.patch());
            }
            torture.motion(period, |message| engine.handle_control(message));
            engine.process_interleaved(&mut buffer, 2);
            for sample in &buffer {
                assert!(sample.is_finite(), "non-finite output in period {period}");
                checksum = checksum.rotate_left(5) ^ u64::from(sample.to_bits());
            }
            if period >= 16 {
                most_voices = most_voices.max(engine.active_voice_count());
            }
        }
        (checksum, most_voices)
    }

    #[test]
    fn torture_is_deterministic_and_finite() {
        let torture = Torture::for_build();
        let (first, _) = run(&torture, 120);
        let (second, _) = run(&torture, 120);
        assert_eq!(first, second);
    }

    #[test]
    fn torture_uses_every_voice_in_each_mode() {
        for mode in [TortureMode::Stack, TortureMode::Normal, TortureMode::Split] {
            let torture = Torture::for_build().with_mode(mode);
            let (_, voices) = run(&torture, 80);
            assert_eq!(
                voices,
                noctum_core::VOICE_COUNT,
                "{mode:?} leaves voices idle"
            );
        }
    }

    #[test]
    fn the_arpeggiator_variant_runs_and_is_finite() {
        let torture = Torture::for_build().with_arpeggiator(true);
        let (_, voices) = run(&torture, 80);
        assert!(voices > 0);
    }

    #[test]
    fn torture_stays_finite_at_every_oversampling_value() {
        for value in OVERSAMPLING_MATRIX {
            let torture = Torture::for_build().with_oversampling(value);
            run(&torture, 60);
        }
    }

    #[test]
    fn the_sweep_names_are_unique_and_every_option_runs() {
        let mut names = std::vec::Vec::new();
        for_each_sweep_setting(|setting| {
            names.push(setting.name());
            let mut engine = engine();
            let mut patch = sweep_baseline();
            let mut messages = std::vec::Vec::new();
            setting.apply(&mut patch, |message| messages.push(message));
            engine.apply_patch_owned(patch);
            for message in messages {
                engine.handle_control(message);
            }
            let mut buffer = std::vec![0.0f32; PERIOD * 2];
            for _ in 0..4 {
                engine.process_interleaved(&mut buffer, 2);
            }
            for note in sweep_notes() {
                engine.note_on(*note, 0.8);
            }
            for _ in 0..8 {
                engine.process_interleaved(&mut buffer, 2);
                assert!(buffer.iter().all(|sample| sample.is_finite()));
            }
        });
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "duplicate sweep names");
    }
}
