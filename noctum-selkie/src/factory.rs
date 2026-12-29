//! The factory patches: sounds that come with the instrument, for a host to put
//! in its library's read-only factory folder or to hold in flash. Each has a
//! [`Sequence`] that shows it off.
//!
//! None has the arpeggiator on Hold, so that every one of them falls silent
//! when the keys are up.

pub mod sequence;

use noctum_core::{
    arp::ArpMode,
    dsp::lfo::LfoWaveform,
    sequencer::{Direction, NoteValue, Pattern, PatternBank, RunMode, ScaleKind},
    tempo::{ClockDivision, LfoSyncDivision},
};

use crate::{
    models::{
        AdditiveModel, CombModel, CombPolarity, ExciterModels, FilterMode, FilterModel, FmModel,
        MalletModel, NoiseModel, PositionModel, ResonatorModels, SawModel, TubeModel,
        WavetableBank, WavetableModel,
    },
    param::ParamId,
    patch::{
        ArpPatch, ClockPatch, DelayPatch, DelaySync, ExciterEngine, ExciterPatch, LfoPatch,
        MOD_SLOTS, ModDestination, ModEnvelopePatch, ModSlot, ModSource, Patch, PlayMode,
        PlayPatch, ResonatorEngine, ResonatorPatch, ReverbPatch,
    },
    program::Program,
};

use self::sequence::{Lane, REST, Sequence, note};

/// A sound that comes with the instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FactoryPatch {
    /// Its folder and name, with `/` between them.
    pub path: &'static str,
    pub patch: Patch,
    pub sequence: Sequence,
}

impl FactoryPatch {
    /// The name without the folder.
    pub fn name(&self) -> &'static str {
        self.path.rsplit('/').next().unwrap_or(self.path)
    }

    /// The pattern of its sequence, under the name of the patch.
    pub fn pattern(&self) -> Pattern {
        self.sequence.pattern(self.name())
    }

    /// The patch with its sequence, as a library keeps it.
    pub fn program(&self) -> Program {
        Program {
            patch: self.patch,
            patterns: PatternBank::from_patterns([self.pattern()], 0),
        }
    }
}

/// Every factory patch in the order of its number, which is what a MIDI program
/// change counts: 001 to 039 folder by folder, then 040 on, folder by folder
/// again.
pub static FACTORY_PATCHES: [FactoryPatch; 64] = [
    FactoryPatch {
        path: "Arp/001-ARP-Comb Pulse",
        patch: Patch {
            exciter: exciter(ExciterEngine::Additive, 0.75, 0.8, 0.2, 0.95),
            resonator: resonator(ResonatorEngine::Comb, 0.75, 0.991_523_44, 0.4, 1.0),
            play: PlayPatch {
                legato: true,
                ..glide(0.0, 1.0)
            },
            lfo: lfo(0.270_644_37, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.6, 0.0, 0.5),
            lfo2: lfo(0.7, LfoWaveform::Triangle, true),
            envelope2: envelope(0.0, 0.6, 0.0, 0.5),
            modulation: routes(&[route(
                ModSource::Lfo,
                ModDestination::ResonatorBrightness,
                0.2,
            )]),
            arp: arp(ArpMode::Up, 2),
            clock: clock(124.0, ClockDivision::Eighth),
            delay: DelayPatch {
                time: 0.636_191_25,
                ..delay(0.784_238_3, DelaySync::EighthDotted, 0.35, 0.617_773_6)
            },
            reverb: reverb(0.204_277_74, 0.5, 0.56),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 50,
                    every: NoteValue::Half,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[0, -40, 20, -70],
                },
                Lane {
                    target: ParamId::ExciterContour,
                    amount: 35,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 30, 0, 100, -20],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Arp/002-ARP-Glass Steps",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.45, 0.25, 0.15, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.33, 0.5, 0.45, 1.0),
            play: glide(0.0, 0.6),
            lfo: lfo(0.182, LfoWaveform::Triangle, false),
            lfo2: lfo(0.092, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.5, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.15),
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            arp: arp(ArpMode::UpDown, 2),
            clock: clock(96.0, ClockDivision::Eighth),
            reverb: reverb(0.35, 0.6, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 35,
                every: NoteValue::Eighth,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 40, -30, 70, -10, 20, 90],
            }],
        },
    },
    FactoryPatch {
        path: "Arp/003-ARP-Random Drops",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.65, 1.0, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 1.0, 0.55, 0.45, 0.85),
            lfo: synced(LfoSyncDivision::Step1, LfoWaveform::SampleAndHold, true),
            lfo2: lfo(0.149, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.425, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, -0.3),
                route(ModSource::Envelope2, ModDestination::Pitch, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            arp: arp(ArpMode::Random, 3),
            clock: clock(100.0, ClockDivision::Eighth),
            delay: delay(0.3, DelaySync::Quarter, 0.45, 0.55),
            reverb: reverb(0.3, 0.55, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ReverbMix,
                amount: 30,
                every: NoteValue::Quarter,
                glide: false,
                direction: Direction::Forward,
                values: &[-40, 0, 80, -20, 30],
            }],
        },
    },
    FactoryPatch {
        path: "Arp/004-ARP-String Run",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.65, 0.0, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.0, 0.55, 0.45, 0.53),
            lfo: lfo(0.137, LfoWaveform::Triangle, false),
            lfo2: lfo(0.053, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.575, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.3),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
            ]),
            arp: arp(ArpMode::Up, 2),
            clock: clock(112.0, ClockDivision::Sixteenth),
            delay: delay(0.28, DelaySync::EighthDotted, 0.45, 0.5),
            reverb: reverb(0.15, 0.45, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorDamping,
                    amount: 25,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-40, 0, 30, 60, 0],
                },
                Lane {
                    target: ParamId::DelayMix,
                    amount: 25,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 60, -30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Bass/005-BASS-Acid Line",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.75, 0.0, 0.5, 1.0),
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    filter: FilterModel {
                        mode: FilterMode::Low,
                        drive: 0.6,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Filter, 0.0, 0.45, 0.22, 0.8)
            },
            play: glide(0.22, 0.8),
            lfo2: lfo(0.073, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.586, 0.0, 0.5),
            envelope2: envelope(0.0, 0.476, 0.0, 0.5),
            modulation: routes(&[
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.4,
                ),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.2),
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.15),
            ]),
            clock: clock(128.0, ClockDivision::Sixteenth),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Phrygian),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(0),
                note(12).slide(),
                note(0).soft(),
                note(3).accent(),
                REST,
                note(0),
                note(10).slide(),
                note(12),
                note(0).accent(),
                REST,
                note(0),
                note(7).slide(),
                note(3),
                note(15).accent(),
                note(0).slide(),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorBrightness,
                    amount: 45,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-30, -15, 0, 25, 55, 90, 35, -10],
                },
                Lane {
                    target: ParamId::ResonatorDamping,
                    amount: 20,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[30, 0, -40, -20],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Bass/006-BASS-Growl",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.6, 0.25, 0.9, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.55, 0.4, 0.45, 0.85),
            play: glide(0.2, 0.6),
            lfo: synced(LfoSyncDivision::Steps2, LfoWaveform::Triangle, true),
            lfo2: synced(LfoSyncDivision::Steps8, LfoWaveform::ReverseSaw, false),
            envelope: envelope(0.25, 0.695, 0.2, 0.619),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.35),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.4),
            ]),
            clock: clock(92.0, ClockDivision::Sixteenth),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent().lasting(8),
                REST,
                REST,
                REST,
                note(-2).lasting(6),
                REST,
                REST,
                note(0).soft(),
                note(3).accent().lasting(8),
                REST,
                REST,
                REST,
                note(5).lasting(3),
                REST,
                note(-2).lasting(3),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::LfoRate,
                amount: 35,
                every: NoteValue::Quarter,
                glide: true,
                direction: Direction::Forward,
                values: &[-30, 10, -10, 60, 20, 100],
            }],
        },
    },
    FactoryPatch {
        path: "Bass/007-BASS-Knock Bass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.45, 1.0, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.05, 0.4, 0.45, 1.0),
            lfo: lfo(0.285, LfoWaveform::SampleAndHold, false),
            lfo2: lfo(0.123, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.401, 0.0, 0.401),
            modulation: routes(&[
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::Envelope2, ModDestination::Pitch, 0.35),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.12),
                route(ModSource::Lfo, ModDestination::ResonatorBrightness, 0.2),
            ]),
            clock: clock(96.0, ClockDivision::Sixteenth),
            delay: delay(0.12, DelaySync::EighthDotted, 0.35, 0.45),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 60,
            notes: &[
                note(0).accent(),
                REST,
                REST,
                note(0),
                REST,
                REST,
                note(0).soft(),
                REST,
                note(7).accent(),
                REST,
                REST,
                note(5),
                REST,
                note(3),
                REST,
                note(0).repeated(2),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Eighth,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 40, -30, 20, 80],
                },
                Lane {
                    target: ParamId::DelayMix,
                    amount: 25,
                    every: NoteValue::Quarter,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[-100, -100, -100, 100],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Bass/008-BASS-Round Bass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.5, 0.0, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.1, 0.45, 0.42, 0.85),
            lfo2: lfo(0.149, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.599, 0.0, 0.575),
            modulation: routes(&[
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.15),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
            ]),
            clock: clock(108.0, ClockDivision::Sixteenth),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 56,
            notes: &[
                note(0).accent(),
                REST,
                note(0).soft(),
                note(12),
                REST,
                note(0),
                REST,
                note(7),
                note(0).accent(),
                REST,
                note(10).soft(),
                REST,
                note(12),
                REST,
                note(7).lasting(2),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-40, 0, 30, 70, 20, -20],
                },
                Lane {
                    target: ParamId::ResonatorDamping,
                    amount: 20,
                    every: NoteValue::Eighth,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 0, 60, 0, -40, 0, 30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Bass/009-BASS-Rubber Bass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.25, 1.0, 0.7, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.0, 0.45, 0.4, 1.0),
            play: glide(0.2, 0.62),
            lfo: lfo(0.239, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.619, 0.0, 0.575),
            envelope2: envelope(0.0, 0.52, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.45),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorBrightness,
                    0.35,
                ),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.15),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(104.0, ClockDivision::Sixteenth),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MinorPentatonic),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(0).slide(),
                note(12),
                REST,
                note(3),
                REST,
                note(0).slide(),
                note(7).slide(),
                REST,
                note(0).accent(),
                note(10),
                REST,
                note(12).slide(),
                note(0),
                REST,
                note(5),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorBrightness,
                amount: 35,
                every: NoteValue::Sixteenth,
                glide: false,
                direction: Direction::Forward,
                values: &[0, 20, -30, 60, -50, 10, 80],
            }],
        },
    },
    FactoryPatch {
        path: "Bass/010-BASS-Sub Pulse",
        patch: Patch {
            exciter: exciter(ExciterEngine::Additive, 0.35, 0.55, 0.9, 1.0),
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.6, 0.35, 1.0),
            lfo: lfo(0.191, LfoWaveform::Triangle, false),
            lfo2: synced(LfoSyncDivision::StepOneHalf, LfoWaveform::ReverseSaw, true),
            envelope: envelope(0.0, 0.564, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.4),
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.2),
                route(ModSource::Lfo2, ModDestination::Level, 0.5),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.15),
                route(ModSource::ModWheel, ModDestination::ExciterShape, -0.3),
            ]),
            clock: clock(118.0, ClockDivision::Sixteenth),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).lasting(3),
                note(0).lasting(2),
                REST,
                note(0).lasting(3),
                REST,
                note(0),
                note(12).soft(),
                REST,
                note(0).lasting(3),
                note(0),
                REST,
                note(-5).lasting(3),
                REST,
                note(-2),
                REST,
                note(0),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 30,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-30, 20, 60, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Keys/011-KEYS-Drift Organ",
        patch: Patch {
            exciter: exciter(ExciterEngine::Additive, 0.55, 1.0, 1.0, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.02, 0.6, 0.35, 0.7),
            lfo: lfo(0.748, LfoWaveform::Triangle, false),
            lfo2: lfo(0.182, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.476, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.11),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo, ModDestination::Level, 0.2),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.3),
            ]),
            clock: clock(88.0, ClockDivision::Sixteenth),
            reverb: reverb(0.3, 0.6, 0.5),
            play: poly(PlayPatch::DEFAULT),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(12),
                REST,
                REST,
                note(12).soft(),
                note(8).lasting(12),
                REST,
                REST,
                note(15).soft(),
                note(3).lasting(12),
                REST,
                REST,
                note(7).soft(),
                note(10).lasting(8),
                REST,
                note(7).lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ReverbMix,
                amount: 20,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[-50, 0, 60, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Keys/012-KEYS-Glass Clav",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.75, 0.43, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.0, 0.6, 0.5, 1.0),
            play: poly(glide(0.0, 0.82)),
            lfo: lfo(0.295, LfoWaveform::SampleAndHold, false),
            lfo2: lfo(0.092, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.445, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Envelope2, ModDestination::ExciterShape, 0.5),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.15),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.7),
            ]),
            clock: clock(102.0, ClockDivision::Sixteenth),
            delay: delay(0.12, DelaySync::Sixteenth, 0.3, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Dorian),
            root: 48,
            every: NoteValue::Sixteenth,
            swing: 58,
            notes: &[
                note(0).accent(),
                note(12).soft(),
                REST,
                note(0),
                REST,
                note(10),
                note(12).accent(),
                REST,
                note(0).soft(),
                note(3),
                REST,
                note(5),
                REST,
                note(7).repeated(2),
                REST,
                note(10),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterShape,
                    amount: 40,
                    every: NoteValue::Eighth,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 60, -40, 20, -60, 80],
                },
                Lane {
                    target: ParamId::PlayDamper,
                    amount: 30,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 100, 0, -100],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Keys/015-KEYS-Stiff Piano",
        patch: Patch {
            exciter: exciter(ExciterEngine::Additive, 0.7, 0.85, 0.15, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.35, 0.6, 0.25, 0.74),
            play: poly(glide(0.0, 0.6)),
            lfo: lfo(0.217, LfoWaveform::Triangle, false),
            lfo2: lfo(0.313, LfoWaveform::SampleAndHold, false),
            envelope2: envelope(0.0, 0.675, 0.0, 0.619),
            modulation: routes(&[
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::Envelope2, ModDestination::ExciterShape, -0.35),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.12),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.2),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.3),
            ]),
            clock: clock(76.0, ClockDivision::Sixteenth),
            reverb: reverb(0.25, 0.55, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(8),
                note(3).soft(),
                note(7).soft(),
                note(10).soft(),
                REST,
                REST,
                note(-4).lasting(8),
                note(0).soft(),
                note(3).soft(),
                note(8).soft(),
                REST,
                REST,
                note(-2).lasting(8),
                note(2).soft(),
                note(5).soft().lasting(8),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorBrightness,
                amount: 20,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 50, -30, 30],
            }],
        },
    },
    FactoryPatch {
        path: "Keys/016-KEYS-Tine Keys",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.4, 1.0, 0.2, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.0, 0.55, 0.3, 0.67),
            play: poly(glide(0.0, 0.75)),
            lfo: lfo(0.693, LfoWaveform::Triangle, false),
            lfo2: lfo(0.137, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.489, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo, ModDestination::Level, 0.35),
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.1),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
            ]),
            clock: clock(92.0, ClockDivision::Sixteenth),
            reverb: reverb(0.22, 0.5, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(6),
                REST,
                note(7),
                REST,
                note(3).lasting(4),
                REST,
                note(10),
                REST,
                note(-2).lasting(6),
                REST,
                note(5),
                REST,
                note(2).lasting(4),
                REST,
                note(7).soft(),
                note(12).soft(),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 20,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 40, -20, 60],
            }],
        },
    },
    FactoryPatch {
        path: "Lead/017-LEAD-Glide Lead",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.65, 0.15, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.2, 0.55, 0.35, 0.72),
            play: glide(0.25, 0.7),
            lfo: lfo(0.735, LfoWaveform::Triangle, true),
            lfo2: lfo(0.209, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.711, 0.2, 0.675),
            envelope2: envelope(0.0, 0.675, 0.0, 0.619),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.18),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.4),
                route(ModSource::Envelope2, ModDestination::ExciterColour, -0.25),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.4),
            ]),
            clock: clock(110.0, ClockDivision::Sixteenth),
            delay: delay(0.25, DelaySync::EighthDotted, 0.4, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).lasting(6),
                REST,
                note(3).slide(),
                note(7).lasting(6),
                REST,
                note(10).slide(),
                note(12).accent().lasting(8),
                REST,
                REST,
                note(10).slide(),
                note(7).lasting(4),
                REST,
                note(3).slide(),
                note(5),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorBrightness,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 50, -20, 70],
            }],
        },
    },
    FactoryPatch {
        path: "Lead/018-LEAD-Step Voltage",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.7, 0.45, 0.6, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.5, 0.6, 0.4, 1.0),
            lfo: synced(LfoSyncDivision::Steps4, LfoWaveform::Square, false),
            lfo2: lfo(0.224, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.544, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.25),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.35),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
            ]),
            clock: clock(116.0, ClockDivision::Sixteenth),
            delay: delay(0.22, DelaySync::EighthDotted, 0.4, 0.55),
            reverb: reverb(0.12, 0.4, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(7),
                note(12),
                note(7),
                note(3).accent(),
                note(10),
                note(15),
                note(10),
                note(5).accent(),
                note(12),
                note(17),
                note(12),
                note(-2).accent(),
                note(5),
                note(10).lasting(2),
                note(5),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 50,
                    every: NoteValue::Half,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[0, 40, -40, 80],
                },
                Lane {
                    target: ParamId::ExciterShape,
                    amount: 35,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-40, 0, 40, 80, 0],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Lead/019-LEAD-Sync Scream",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    fm: FmModel {
                        fine: 0.3,
                        feedback: 0.35,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Fm, 0.55, 0.55, 0.95, 1.0)
            },
            resonator: resonator(ResonatorEngine::Filter, 0.65, 0.6, 0.3, 1.0),
            play: glide(0.18, 0.75),
            lfo: lfo(0.754, LfoWaveform::Triangle, true),
            lfo2: lfo(0.264, LfoWaveform::Saw, false),
            envelope: envelope(0.0, 0.77, 0.2, 0.651),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterShape, 0.45),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.3),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.25),
                route(ModSource::Lfo, ModDestination::Pitch, 0.12),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::ModWheel, ModDestination::ExciterShape, 0.3),
            ]),
            clock: clock(124.0, ClockDivision::Sixteenth),
            delay: delay(0.22, DelaySync::Eighth, 0.4, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(12).accent(),
                REST,
                note(12),
                note(10),
                REST,
                note(7).slide(),
                REST,
                note(3),
                note(5).accent(),
                REST,
                note(7).slide(),
                note(10),
                REST,
                note(12).slide(),
                note(15).lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 40,
                every: NoteValue::Quarter,
                glide: true,
                direction: Direction::Forward,
                values: &[0, -50, 30, 80, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Lead/021-LEAD-Vowel Talk",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.75, 0.3, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.1, 0.55, 0.55, 0.85),
            play: glide(0.15, 0.62),
            lfo: lfo(0.452, LfoWaveform::Triangle, false),
            lfo2: lfo(0.161, LfoWaveform::Triangle, false),
            envelope: envelope(0.401, 0.651, 0.0, 0.619),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.28),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.12),
                route(ModSource::Envelope, ModDestination::ExciterShape, -0.3),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ExciterShape, 0.5),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
            ]),
            clock: clock(100.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::Quarter, 0.35, 0.5),
            reverb: reverb(0.2, 0.45, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Dorian),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(0).soft(),
                REST,
                note(3),
                REST,
                note(5),
                note(7).slide(),
                REST,
                note(10).accent(),
                REST,
                note(7),
                note(3).slide(),
                REST,
                note(0),
                note(-2),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 45,
                every: NoteValue::Eighth,
                glide: true,
                direction: Direction::Forward,
                values: &[-60, 40, -20, 80, 0, -40, 60],
            }],
        },
    },
    FactoryPatch {
        path: "Lead/022-LEAD-Whistler",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.6, 0.7, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.0, 0.75, 0.12, 0.6),
            play: glide(0.3, 0.5),
            lfo: lfo(0.72, LfoWaveform::Triangle, false),
            lfo2: lfo(0.645, LfoWaveform::Triangle, false),
            envelope: envelope(0.619, 0.75, 0.6, 0.675),
            envelope2: envelope(0.0, 0.52, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.2),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
                route(ModSource::Lfo2, ModDestination::Level, 0.35),
                route(ModSource::Envelope2, ModDestination::Pitch, -0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, 0.4),
            ]),
            clock: clock(84.0, ClockDivision::Sixteenth),
            delay: delay(0.3, DelaySync::QuarterDotted, 0.45, 0.5),
            reverb: reverb(0.3, 0.6, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 72,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(10),
                REST,
                REST,
                note(2).slide(),
                note(3).lasting(10),
                REST,
                REST,
                note(7).slide(),
                note(5).lasting(10),
                REST,
                REST,
                note(3).slide(),
                note(2).lasting(8),
                REST,
                note(-2).lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorStructure,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 60, 0, 100],
            }],
        },
    },
    FactoryPatch {
        path: "Mallet/024-MALLET-Marimba Phase",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.4, 0.9, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.33, 0.45, 0.5, 1.0),
            play: poly(glide(0.0, 0.5)),
            lfo: lfo(0.108, LfoWaveform::Triangle, false),
            lfo2: lfo(0.245, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.544, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.08),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Envelope2, ModDestination::Level, 0.3),
            ]),
            clock: clock(112.0, ClockDivision::Sixteenth),
            reverb: reverb(0.2, 0.4, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MinorPentatonic),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(7),
                note(3),
                note(10),
                note(7),
                note(12),
                REST,
                note(3),
                note(0).soft(),
                note(7),
                note(3),
                REST,
                note(5),
                note(12),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 30,
                every: NoteValue::Eighth,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 30, 60, 0, -40, -20, 50],
            }],
        },
    },
    FactoryPatch {
        path: "Mallet/026-MALLET-Rolled Bar",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.5, 0.8, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.33, 0.5, 0.35, 0.7),
            lfo: lfo(0.325, LfoWaveform::Triangle, false),
            lfo2: lfo(0.172, LfoWaveform::Triangle, false),
            envelope: envelope(0.651, 0.75, 1.0, 0.675),
            envelope2: envelope(0.825, 0.75, 1.0, 0.675),
            modulation: routes(&[
                route(ModSource::Velocity, ModDestination::ExciterContour, 0.12),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Envelope, ModDestination::Level, 0.7),
                route(ModSource::ModWheel, ModDestination::ExciterContour, -0.6),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.3),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorStructure,
                    0.2,
                ),
            ]),
            clock: clock(80.0, ClockDivision::Sixteenth),
            reverb: reverb(0.3, 0.6, 0.55),
            play: poly(PlayPatch::DEFAULT),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(14),
                REST,
                REST,
                REST,
                note(-4).lasting(14),
                REST,
                REST,
                REST,
                note(3).lasting(14),
                REST,
                REST,
                REST,
                note(-2).lasting(6),
                REST,
                note(2).lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorBrightness,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-20, 40, 0, 70],
            }],
        },
    },
    FactoryPatch {
        path: "Mallet/027-MALLET-Temple Bell",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.6, 1.0, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.9, 0.65, 0.12, 0.6),
            play: poly(glide(0.0, 0.15)),
            lfo: lfo(0.655, LfoWaveform::Triangle, false),
            lfo2: lfo(0.191, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.425, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.05),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.25),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(70.0, ClockDivision::Sixteenth),
            delay: delay(0.15, DelaySync::Half, 0.4, 0.4),
            reverb: reverb(0.45, 0.8, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Phrygian),
            root: 48,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).accent(),
                REST,
                REST,
                REST,
                REST,
                REST,
                note(7).soft(),
                REST,
                REST,
                REST,
                note(3),
                REST,
                REST,
                REST,
                REST,
                REST,
                note(-5),
                REST,
                REST,
                REST,
                REST,
                REST,
                note(10).soft(),
                REST,
                REST,
                REST,
                note(2),
                REST,
                REST,
                REST,
                REST,
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 30,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 60, -40, 30],
            }],
        },
    },
    FactoryPatch {
        path: "Mallet/028-MALLET-Tom Circle",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.55, 0.35, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.62, 0.4, 0.62, 1.0),
            play: glide(0.0, 0.55),
            lfo: lfo(0.343, LfoWaveform::SampleAndHold, false),
            lfo2: lfo(0.149, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.489, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Envelope2, ModDestination::Pitch, 0.4),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.2),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
            ]),
            clock: clock(104.0, ClockDivision::Sixteenth),
            reverb: reverb(0.15, 0.4, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: None,
            root: 48,
            every: NoteValue::Sixteenth,
            swing: 57,
            notes: &[
                note(0).accent(),
                REST,
                note(0).soft(),
                note(7),
                REST,
                note(0),
                note(12).accent(),
                REST,
                note(3),
                REST,
                note(3).soft(),
                note(10),
                note(0).accent(),
                REST,
                note(7).repeated(3),
                note(5),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 45,
                    every: NoteValue::Eighth,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[0, -50, 30, 80, -20, 50],
                },
                Lane {
                    target: ParamId::ExciterContour,
                    amount: 60,
                    every: NoteValue::Quarter,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[0, 0, 0, 45],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Pad/029-PAD-Bowed Glass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.5, 0.05, 0.9, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.0, 0.55, 0.3, 0.75),
            play: poly(glide(0.2, 0.35)),
            lfo: lfo(0.161, LfoWaveform::Triangle, false),
            lfo2: lfo(0.053, LfoWaveform::Triangle, false),
            envelope: envelope(0.75, 0.75, 1.0, 0.77),
            envelope2: envelope(0.901, 0.869, 0.3, 0.75),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.25),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.06),
                route(ModSource::Envelope, ModDestination::Level, 0.55),
                route(ModSource::Envelope2, ModDestination::ExciterShape, 0.4),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(72.0, ClockDivision::Sixteenth),
            reverb: reverb(0.3, 0.6, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                REST,
                REST,
                note(8).lasting(16),
                REST,
                REST,
                REST,
                note(3).lasting(16),
                REST,
                REST,
                REST,
                note(10).lasting(8),
                REST,
                note(7).lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 35,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 50, 100, 30, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Pad/030-PAD-Slow Sweep",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.8, 0.0, 1.0, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.3, 0.6, 0.55, 0.34),
            play: poly(glide(0.3, 0.4)),
            lfo: lfo(0.092, LfoWaveform::Triangle, false),
            lfo2: lfo(0.224, LfoWaveform::Triangle, false),
            envelope: envelope(0.695, 0.75, 1.0, 0.794),
            envelope2: envelope(0.869, 0.901, 0.0, 0.75),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.35),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.3),
                route(ModSource::Envelope, ModDestination::Level, 0.7),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorBrightness,
                    0.35,
                ),
            ]),
            clock: clock(68.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::Half, 0.45, 0.45),
            reverb: reverb(0.35, 0.65, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                REST,
                REST,
                note(-4).lasting(16),
                REST,
                REST,
                REST,
                note(-7).lasting(16),
                REST,
                REST,
                REST,
                note(-2).lasting(16),
                REST,
                REST,
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorDamping,
                amount: 20,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, -50, 30, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Pad/031-PAD-Tide Choir",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    additive: AdditiveModel {
                        partials: 0.85,
                        odd_even: 0.3,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Additive, 0.6, 0.8, 1.0, 1.0)
            },
            resonator: resonator(ResonatorEngine::Comb, 0.03, 0.55, 0.3, 0.52),
            play: poly(glide(0.2, 0.4)),
            lfo: lfo(0.2, LfoWaveform::Triangle, false),
            lfo2: lfo(0.123, LfoWaveform::Triangle, false),
            envelope: envelope(0.726, 0.75, 1.0, 0.794),
            envelope2: envelope(0.849, 0.825, 0.5, 0.75),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.3),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.35),
                route(ModSource::Envelope, ModDestination::Level, 0.8),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorStructure,
                    0.04,
                ),
                route(ModSource::Lfo, ModDestination::Pitch, 0.08),
                route(ModSource::ModWheel, ModDestination::ExciterShape, -0.4),
            ]),
            clock: clock(74.0, ClockDivision::Sixteenth),
            delay: delay(0.18, DelaySync::QuarterDotted, 0.4, 0.45),
            reverb: reverb(0.3, 0.65, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Dorian),
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                REST,
                REST,
                note(3).lasting(16),
                REST,
                REST,
                REST,
                note(-2).lasting(16),
                REST,
                REST,
                REST,
                note(5).lasting(8),
                REST,
                note(2).lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-20, 20, 60, 0, -40],
            }],
        },
    },
    FactoryPatch {
        path: "Pluck/032-PLUCK-Chorus Harp",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.65, 0.8, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.04, 0.6, 0.2, 0.8),
            play: glide(0.0, 0.3),
            lfo: lfo(0.433, LfoWaveform::Triangle, false),
            lfo2: lfo(0.172, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.425, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.06),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.4),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::Envelope, ModDestination::ResonatorStructure, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.6),
            ]),
            clock: clock(90.0, ClockDivision::Sixteenth),
            delay: delay(0.18, DelaySync::QuarterDotted, 0.4, 0.45),
            reverb: reverb(0.3, 0.65, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Lydian),
            root: 48,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0),
                note(4),
                note(7),
                note(11),
                note(12),
                note(16),
                note(19),
                note(23),
                note(24),
                note(23),
                note(19),
                note(16),
                note(12),
                note(11),
                note(7),
                note(4),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 30,
                every: NoteValue::Quarter,
                glide: true,
                direction: Direction::Forward,
                values: &[-50, 0, 50, 100, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Pluck/033-PLUCK-Koto Bend",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.75, 0.7, 0.0, 1.0),
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        strike: 0.55,
                        pickup: 0.4,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.15, 0.65, 0.3, 1.0)
            },
            play: glide(0.0, 0.45),
            lfo: lfo(0.726, LfoWaveform::Triangle, true),
            lfo2: lfo(0.217, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.651, 0.0, 0.619),
            envelope2: envelope(0.0, 0.461, 0.0, 0.425),
            modulation: routes(&[
                route(ModSource::Envelope2, ModDestination::Pitch, -0.45),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(ModSource::Lfo, ModDestination::Pitch, 0.14),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.25),
                route(ModSource::Envelope, ModDestination::ResonatorStructure, 0.3),
            ]),
            clock: clock(86.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::Quarter, 0.35, 0.5),
            reverb: reverb(0.2, 0.5, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::HarmonicMinor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                REST,
                note(2),
                note(3),
                REST,
                note(7).lasting(6),
                REST,
                REST,
                note(8).accent(),
                REST,
                note(7),
                note(3),
                REST,
                note(2),
                note(0).lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorStructure,
                amount: 20,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 60, 0, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Pluck/035-PLUCK-Nylon Run",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.55, 0.9, 0.12, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.0, 0.55, 0.3, 1.0),
            play: glide(0.0, 0.5),
            lfo: lfo(0.275, LfoWaveform::Triangle, false),
            lfo2: lfo(0.053, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.619, 0.0, 0.575),
            modulation: routes(&[
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.25),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.2),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
            ]),
            clock: clock(96.0, ClockDivision::Sixteenth),
            reverb: reverb(0.2, 0.45, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(7),
                note(12),
                note(15),
                note(14),
                note(12),
                note(7),
                note(3),
                note(5).accent(),
                note(12),
                note(17),
                note(20),
                note(19),
                note(17),
                note(12),
                note(8),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorDamping,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-40, 0, 40, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Pluck/036-PLUCK-Rain Wire",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.7, 0.15, 0.3, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.75, 0.6, 0.25, 1.0),
            lfo: lfo(0.599, LfoWaveform::SampleAndHold, false),
            lfo2: lfo(0.123, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.575, 0.0, 0.575),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.3),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.45),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(82.0, ClockDivision::Sixteenth),
            delay: delay(0.35, DelaySync::EighthDotted, 0.55, 0.5),
            reverb: reverb(0.35, 0.7, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MinorPentatonic),
            root: 72,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).sometimes(80),
                note(7).sometimes(50),
                note(12),
                note(3).sometimes(70),
                REST,
                note(10).sometimes(60),
                note(15),
                REST,
                note(7).sometimes(40),
                note(0),
                note(19).sometimes(30),
                REST,
                note(3),
                note(12).sometimes(60),
                REST,
                note(5),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 40,
                    every: NoteValue::Eighth,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[20, -60, 80, -20, 40],
                },
                Lane {
                    target: ParamId::DelayMix,
                    amount: 20,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 60, -40, 20],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Wind/037-WIND-Breath Flute",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.5, 1.0, 0.8, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 0.0, 0.45, 0.3, 1.0),
            play: glide(0.12, 0.6),
            lfo: lfo(0.732, LfoWaveform::Triangle, true),
            lfo2: lfo(0.28, LfoWaveform::Triangle, false),
            envelope: envelope(0.619, 0.726, 1.0, 0.619),
            envelope2: envelope(0.0, 0.5, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.15),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
                route(ModSource::Lfo2, ModDestination::Level, 0.25),
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.35),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.25),
            ]),
            clock: clock(88.0, ClockDivision::Sixteenth),
            reverb: reverb(0.3, 0.55, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Dorian),
            root: 72,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0),
                note(2),
                note(3).lasting(6),
                REST,
                note(7).lasting(6),
                REST,
                REST,
                note(5),
                note(3),
                note(2).lasting(6),
                REST,
                note(-2),
                note(0).lasting(8),
                REST,
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ReverbMix,
                amount: 20,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 60, 0, -40],
            }],
        },
    },
    FactoryPatch {
        path: "Wind/038-WIND-Hollow Reed",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.6, 1.0, 0.75, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 0.5, 0.6, 0.25, 1.0),
            play: glide(0.15, 0.6),
            lfo: lfo(0.707, LfoWaveform::Triangle, false),
            lfo2: lfo(0.123, LfoWaveform::Triangle, false),
            envelope: envelope(0.599, 0.726, 0.5, 0.619),
            envelope2: envelope(0.476, 0.619, 1.0, 0.575),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.13),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.12),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
                route(ModSource::Envelope2, ModDestination::Level, 0.6),
            ]),
            clock: clock(90.0, ClockDivision::Sixteenth),
            reverb: reverb(0.25, 0.5, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(6),
                REST,
                note(3).lasting(3),
                REST,
                note(5).lasting(6),
                REST,
                note(7).slide(),
                note(8).lasting(6),
                REST,
                note(7).lasting(3),
                REST,
                note(3).lasting(6),
                REST,
                note(2).slide(),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 25,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 50, -30, 20],
            }],
        },
    },
    FactoryPatch {
        path: "Wind/039-WIND-Overblow",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.55, 0.2, 0.9, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 0.15, 0.55, 0.2, 0.9),
            play: glide(0.1, 0.7),
            lfo: lfo(0.224, LfoWaveform::Triangle, false),
            lfo2: lfo(0.551, LfoWaveform::SampleAndHold, false),
            envelope: envelope(0.0, 0.575, 0.2, 0.575),
            envelope2: envelope(0.0, 0.489, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.15),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorStructure,
                    0.5,
                ),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorStructure,
                    0.4,
                ),
            ]),
            clock: clock(106.0, ClockDivision::Sixteenth),
            delay: delay(0.18, DelaySync::Eighth, 0.35, 0.45),
            reverb: reverb(0.2, 0.45, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                REST,
                note(0),
                REST,
                note(12).slide(),
                REST,
                note(0),
                note(3).accent(),
                REST,
                note(0),
                REST,
                note(5),
                note(7).slide(),
                REST,
                note(-5).lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ResonatorStructure,
                amount: 35,
                every: NoteValue::Eighth,
                glide: false,
                direction: Direction::Forward,
                values: &[0, 0, 40, 0, 100, -10],
            }],
        },
    },
    FactoryPatch {
        path: "Arp/040-ARP-Octave Ladder",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.35, 0.8, 0.1, 1.0),
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    comb: CombModel {
                        polarity: CombPolarity::Negative,
                        ..ResonatorModels::DEFAULT.comb
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Comb, 0.98, 0.55, 0.45, 1.0)
            },
            play: glide(0.0, 0.62),
            lfo: lfo(0.12, LfoWaveform::Triangle, false),
            lfo2: lfo(0.09, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.46, 0.0, 0.45),
            modulation: routes(&[
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, -0.03),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
            ]),
            arp: ArpPatch {
                repeats: 2,
                relatch: false,
                ..arp(ArpMode::Down, 3)
            },
            clock: clock(108.0, ClockDivision::Sixteenth),
            delay: delay(0.22, DelaySync::EighthDotted, 0.4, 0.5),
            reverb: reverb(0.2, 0.5, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Eighth,
                    glide: true,
                    direction: Direction::BackAndForth,
                    values: &[0, 30, -30, 60, 0, -50, 40],
                },
                Lane {
                    target: ParamId::ResonatorDamping,
                    amount: 20,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -40, 30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Arp/041-ARP-Played Order",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.6, 0.8, 0.0, 1.0),
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    filter: FilterModel {
                        mode: FilterMode::Band,
                        drive: 0.3,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Filter, 0.2, 0.55, 0.35, 0.42)
            },
            play: glide(0.0, 0.62),
            lfo: synced(LfoSyncDivision::Steps16, LfoWaveform::Triangle, false),
            lfo2: lfo(0.2, LfoWaveform::SampleAndHold, false),
            envelope2: envelope(0.0, 0.5, 0.0, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorBrightness, 0.3),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorStructure,
                    0.25,
                ),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.25),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.4),
            ]),
            arp: ArpPatch {
                repeats: 1,
                relatch: true,
                ..arp(ArpMode::Assign, 2)
            },
            clock: clock(118.0, ClockDivision::Sixteenth),
            delay: delay(0.3, DelaySync::HalfTriplet, 0.5, 0.55),
            reverb: reverb(0.15, 0.4, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 35,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::RandomWalk,
                    values: &[0, 40, -20, 70, 20],
                },
                Lane {
                    target: ParamId::ResonatorBrightness,
                    amount: 30,
                    every: NoteValue::Eighth,
                    glide: false,
                    direction: Direction::RandomWalk,
                    values: &[0, -40, 50, -10, 80, 10],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Arp/042-ARP-Pulse Width",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        width: 0.55,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.75, 0.0, 0.75, 1.0)
            },
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.6, 0.4, 1.0),
            play: glide(0.0, 0.62),
            lfo: synced(LfoSyncDivision::Steps8, LfoWaveform::Square, false),
            lfo2: lfo(0.14, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.5, 0.0, 0.46),
            envelope2: envelope(0.0, 0.46, 0.0, 0.45),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.2),
                route(ModSource::Lfo2, ModDestination::ExciterShape, 0.35),
                route(ModSource::Envelope2, ModDestination::Pitch, 0.1),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
                route(ModSource::ModWheel, ModDestination::ExciterShape, 0.4),
            ]),
            arp: ArpPatch {
                repeats: 3,
                relatch: false,
                ..arp(ArpMode::UpDown, 1)
            },
            clock: clock(122.0, ClockDivision::SixteenthSwing),
            delay: delay(0.25, DelaySync::Eighth, 0.45, 0.45),
            reverb: reverb(0.18, 0.4, 0.5),
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 35,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-30, 0, 30, 70, 40, -10],
                },
                Lane {
                    target: ParamId::PlayDamper,
                    amount: 40,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -60, 40],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Arp/043-ARP-Triplet Bells",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    additive: AdditiveModel {
                        partials: 0.8,
                        ..ExciterModels::DEFAULT.additive
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Additive, 0.7, 0.35, 0.05, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    modal: PositionModel {
                        strike: 0.4,
                        pickup: 0.3,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Modal, 0.45, 0.55, 0.4, 0.38)
            },
            play: glide(0.0, 0.62),
            lfo: lfo(0.11, LfoWaveform::Triangle, false),
            lfo2: lfo(0.07, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.25),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.15),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
            ]),
            arp: arp(ArpMode::Random, 2),
            clock: clock(92.0, ClockDivision::EighthTriplet),
            delay: delay(0.2, DelaySync::Quarter, 0.4, 0.55),
            reverb: reverb(0.35, 0.65, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStart { rewind: false },
            scale: None,
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 30,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Random,
                values: &[0, 40, -30, 60, -50],
            }],
        },
    },
    FactoryPatch {
        path: "Bass/044-BASS-Drive Stack",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        width: 0.3,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.65, 0.1, 0.9, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    filter: FilterModel {
                        drive: 0.7,
                        ..ResonatorModels::DEFAULT.filter
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Filter, 0.05, 0.45, 0.45, 0.4)
            },
            play: PlayPatch {
                unison_voices: 3,
                unison_detune: 0.25,
                voice_spread: 0.4,
                ..glide(0.15, 0.75)
            },
            lfo: lfo(0.1, LfoWaveform::Triangle, false),
            lfo2: lfo(0.15, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.58, 0.25, 0.45),
            modulation: routes(&[
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.4,
                ),
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.2),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.3),
            ]),
            clock: clock(124.0, ClockDivision::Sixteenth),
            delay: delay(0.0, DelaySync::Off, 0.3, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent().lasting(4),
                REST,
                note(0),
                note(12).soft(),
                REST,
                note(0).slide(),
                note(3),
                REST,
                note(0).accent().lasting(4),
                REST,
                note(0),
                note(10).slide(),
                REST,
                note(-2),
                note(0).lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ResonatorBrightness,
                    amount: 40,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::BackAndForth,
                    values: &[-40, -10, 20, 60, 30, 0, -20],
                },
                Lane {
                    target: ParamId::Mod1Amount,
                    amount: 25,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 60, -30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Bass/045-BASS-Reese Wall",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    wavetable: WavetableModel {
                        detune: 0.7,
                        ..ExciterModels::DEFAULT.wavetable
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Wavetable, 0.32, 0.9, 1.0, 1.0)
            },
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.5, 0.35, 0.49),
            play: PlayPatch {
                unison_voices: 4,
                unison_detune: 0.35,
                voice_spread: 0.7,
                ..glide(0.25, 0.72)
            },
            lfo: synced(LfoSyncDivision::Steps32, LfoWaveform::ReverseSaw, true),
            lfo2: lfo(0.1, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.6, 0.5, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.25),
                route(ModSource::Lfo2, ModDestination::ExciterShape, -0.15),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.2),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.2),
                route(ModSource::Aftertouch, ModDestination::ExciterShape, -0.4),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(86.0, ClockDivision::Sixteenth),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Phrygian),
            root: 36,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(14),
                REST,
                REST,
                REST,
                note(1).slide().lasting(6),
                REST,
                note(-2).lasting(14),
                REST,
                REST,
                REST,
                note(0).lasting(6),
                REST,
                note(3).slide().lasting(4),
                note(1).slide().lasting(4),
                note(0).lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 30,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-30, 20, -10, 60],
            }],
        },
    },
    FactoryPatch {
        path: "Bass/046-BASS-Pipe Thump",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    fm: FmModel {
                        feedback: 0.3,
                        ..ExciterModels::DEFAULT.fm
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Fm, 0.4, 1.0, 0.65, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    tube: TubeModel {
                        breath: -0.4,
                        ..ResonatorModels::DEFAULT.tube
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Tube, 0.5, 0.4, 0.4, 1.0)
            },
            play: glide(0.12, 0.72),
            lfo: lfo(0.17, LfoWaveform::Triangle, false),
            lfo2: lfo(0.15, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.42, 0.0, 0.4),
            modulation: routes(&[
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.45),
                route(ModSource::Envelope2, ModDestination::Pitch, 0.2),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.1),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.3),
            ]),
            clock: clock(100.0, ClockDivision::Sixteenth),
            delay: delay(0.1, DelaySync::Sixteenth, 0.25, 0.4),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MinorPentatonic),
            root: 36,
            every: NoteValue::Sixteenth,
            swing: 62,
            notes: &[
                note(0).accent(),
                REST,
                REST,
                note(0),
                REST,
                note(12).soft().sometimes(60),
                REST,
                REST,
                note(0).accent(),
                REST,
                note(7),
                REST,
                REST,
                note(5).slide(),
                note(3),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 35,
                    every: NoteValue::Eighth,
                    glide: false,
                    direction: Direction::RandomWalk,
                    values: &[0, 40, -30, 80, -10],
                },
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 30,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 60, -40],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Keys/047-KEYS-Warm Tremolo",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    fm: FmModel {
                        fine: 0.3,
                        feedback: 0.12,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Fm, 0.34, 0.97, 0.95, 1.0)
            },
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.5, 0.4, 0.7),
            play: poly(PlayPatch {
                unison_voices: 2,
                unison_detune: 0.12,
                voice_spread: 0.9,
                ..glide(0.0, 0.7)
            }),
            lfo: lfo(0.72, LfoWaveform::Triangle, false),
            lfo2: lfo(0.08, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.7, 0.15, 0.6),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo, ModDestination::Level, -0.35),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.15),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(84.0, ClockDivision::Sixteenth),
            delay: delay(0.12, DelaySync::Quarter, 0.3, 0.4),
            reverb: reverb(0.25, 0.5, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Major),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(12),
                REST,
                REST,
                REST,
                note(-3).lasting(12),
                REST,
                REST,
                REST,
                note(-7).lasting(12),
                REST,
                REST,
                REST,
                note(-5).lasting(12),
                REST,
                note(2).soft().sometimes(70),
                REST,
            ],
            also: &[
                &[
                    note(4).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                    note(0).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                    note(-3).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                    note(-1).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                ],
                &[
                    note(7).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                    note(4).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                    note(0).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                    note(2).soft().lasting(12),
                    REST,
                    REST,
                    REST,
                ],
            ],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 20,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[-30, 10, 40, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Keys/048-KEYS-Motor Vibes",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    mallet: MalletModel { weight: 0.4 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Mallet, 0.42, 1.0, 0.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    modal: PositionModel {
                        strike: -0.3,
                        pickup: 0.2,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Modal, 0.34, 0.5, 0.22, 0.8)
            },
            play: poly(glide(0.0, 0.45)),
            lfo: lfo(0.69, LfoWaveform::Triangle, false),
            lfo2: lfo(0.1, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Level, -0.55),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.04),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.35),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(96.0, ClockDivision::Sixteenth),
            reverb: reverb(0.3, 0.55, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MelodicMinor),
            root: 60,
            every: NoteValue::Eighth,
            swing: 60,
            notes: &[
                note(0).lasting(6),
                REST,
                note(7),
                note(3).soft(),
                REST,
                note(11).lasting(4),
                REST,
                note(9).soft(),
                note(0).lasting(6),
                REST,
                note(5),
                REST,
                note(2).lasting(4),
                REST,
                note(14).soft(),
                note(12).soft().sometimes(50),
            ],
            also: &[&[
                REST,
                note(3).soft(),
                REST,
                REST,
                note(10).soft(),
                REST,
                REST,
                REST,
                REST,
                note(3).soft(),
                REST,
                REST,
                note(7).soft(),
                REST,
                REST,
                REST,
            ]],
            lanes: &[Lane {
                target: ParamId::LfoRate,
                amount: 30,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, -60, 40, 80],
            }],
        },
    },
    FactoryPatch {
        path: "Keys/049-KEYS-Sweep Strings",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    wavetable: WavetableModel {
                        bank: WavetableBank::Sweep,
                        detune: 0.3,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Wavetable, 0.6, 0.2, 0.75, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        pickup: 0.35,
                        ..ResonatorModels::DEFAULT.string
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.08, 0.55, 0.3, 0.38)
            },
            play: poly(PlayPatch {
                unison_voices: 2,
                unison_detune: 0.2,
                voice_spread: 0.8,
                ..glide(0.0, 0.6)
            }),
            lfo: lfo(0.13, LfoWaveform::Triangle, false),
            lfo2: lfo(0.28, LfoWaveform::Triangle, false),
            envelope: envelope(0.45, 0.7, 0.7, 0.65),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.45),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.06),
                route(ModSource::Envelope, ModDestination::ExciterContour, 0.15),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.35),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
            ]),
            clock: clock(90.0, ClockDivision::Sixteenth),
            reverb: reverb(0.3, 0.6, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Dorian),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(10),
                REST,
                REST,
                note(7).soft(),
                note(-2).lasting(10),
                REST,
                REST,
                note(5).soft(),
                note(-4).lasting(10),
                REST,
                REST,
                note(3).soft(),
                note(-2).lasting(6),
                REST,
                note(2).lasting(6),
                REST,
            ],
            also: &[&[
                note(3).soft().lasting(14),
                REST,
                REST,
                REST,
                note(2).soft().lasting(14),
                REST,
                REST,
                REST,
                note(0).soft().lasting(14),
                REST,
                REST,
                REST,
                note(2).soft().lasting(6),
                REST,
                note(5).soft().lasting(6),
                REST,
            ]],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 35,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::BackAndForth,
                values: &[0, 50, -20, 80, 30, -30],
            }],
        },
    },
    FactoryPatch {
        path: "Keys/050-KEYS-Quill Keys",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        width: 0.8,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.8, 0.0, 0.05, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        strike: 0.85,
                        pickup: 0.25,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.12, 0.75, 0.35, 0.47)
            },
            play: poly(glide(0.0, 0.72)),
            lfo: lfo(0.2, LfoWaveform::Triangle, false),
            lfo2: lfo(0.55, LfoWaveform::SampleAndHold, false),
            modulation: routes(&[
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.15),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.1),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorStructure,
                    0.35,
                ),
            ]),
            clock: clock(100.0, ClockDivision::Sixteenth),
            delay: delay(0.1, DelaySync::SixteenthDotted, 0.25, 0.5),
            reverb: reverb(0.2, 0.4, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::HarmonicMinor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(7),
                note(12),
                note(11),
                note(12),
                note(7),
                note(3),
                note(7),
                note(-1).accent(),
                note(7),
                note(11),
                note(8),
                note(11),
                note(7),
                note(2),
                note(7),
            ],
            also: &[&[
                note(-12).lasting(8),
                REST,
                REST,
                REST,
                note(-12).lasting(8),
                REST,
                REST,
                REST,
                note(-13).lasting(8),
                REST,
                REST,
                REST,
                note(-13).lasting(8),
                REST,
                REST,
                REST,
            ]],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-30, 20, 50, 0],
                },
                Lane {
                    target: ParamId::PlayDamper,
                    amount: 30,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 60, -40],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Lead/051-LEAD-Super Stack",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        scrape: 0.05,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.45, 0.08, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    comb: CombModel {
                        tuning: 0.3,
                        ..ResonatorModels::DEFAULT.comb
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Comb, 0.03, 0.45, 0.52, 0.71)
            },
            play: PlayPatch {
                unison_voices: 5,
                unison_detune: 0.4,
                voice_spread: 0.9,
                ..glide(0.14, 0.7)
            },
            lfo: lfo(0.73, LfoWaveform::Triangle, false),
            lfo2: lfo(0.11, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.65, 0.4, 0.6),
            envelope2: envelope(0.7, 0.7, 1.0, 0.6),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.05),
                route(ModSource::Lfo, ModDestination::Pitch, 0.1),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.2),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(128.0, ClockDivision::Sixteenth),
            delay: delay(0.25, DelaySync::EighthDotted, 0.45, 0.55),
            reverb: reverb(0.25, 0.6, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent().lasting(6),
                REST,
                note(7).lasting(4),
                REST,
                note(3).slide(),
                note(5).slide().lasting(8),
                REST,
                note(10).accent().lasting(6),
                REST,
                note(7).slide(),
                note(8).lasting(8),
                REST,
                note(3),
                note(5).slide(),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::BackAndForth,
                    values: &[-20, 10, 40, 70],
                },
                Lane {
                    target: ParamId::DelayMix,
                    amount: 25,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -60, 60, 0],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Lead/052-LEAD-Glass Reed",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    wavetable: WavetableModel {
                        bank: WavetableBank::Sparse,
                        detune: 0.15,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Wavetable, 0.65, 0.55, 0.9, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    tube: TubeModel {
                        reed: 0.4,
                        ..ResonatorModels::DEFAULT.tube
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Tube, 0.2, 0.55, 0.3, 0.52)
            },
            play: glide(0.3, 0.68),
            lfo: lfo(0.72, LfoWaveform::Triangle, true),
            lfo2: lfo(0.16, LfoWaveform::Triangle, false),
            envelope: envelope(0.45, 0.65, 0.6, 0.55),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.13),
                route(ModSource::Envelope, ModDestination::ExciterShape, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.12),
                route(ModSource::Aftertouch, ModDestination::ExciterShape, -0.35),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.4),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(94.0, ClockDivision::Sixteenth),
            delay: delay(0.22, DelaySync::Quarter, 0.4, 0.5),
            reverb: reverb(0.22, 0.5, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Mixolydian),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).lasting(8),
                REST,
                note(2).slide(),
                note(4).slide().lasting(6),
                REST,
                note(7).lasting(4),
                note(9).slide(),
                note(10).accent().lasting(10),
                REST,
                REST,
                note(9).slide(),
                note(7).slide().lasting(4),
                note(4),
                REST,
                note(2).slide(),
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 35,
                every: NoteValue::Quarter,
                glide: true,
                direction: Direction::RandomWalk,
                values: &[0, 40, -40, 60, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Lead/053-LEAD-Fifth Flash",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    additive: AdditiveModel {
                        odd_even: 0.75,
                        ..ExciterModels::DEFAULT.additive
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Additive, 0.75, 1.0, 0.9, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        strike: -0.5,
                        pickup: 0.6,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.2, 0.65, 0.25, 0.63)
            },
            play: glide(0.1, 0.65),
            lfo: lfo(0.74, LfoWaveform::Triangle, false),
            lfo2: synced(LfoSyncDivision::Steps4, LfoWaveform::Saw, false),
            envelope: envelope(0.0, 0.55, 0.3, 0.5),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo, ModDestination::Pitch, 0.1),
                route(ModSource::Lfo2, ModDestination::ExciterShape, -0.35),
                route(
                    ModSource::Velocity,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::ModWheel, ModDestination::ExciterShape, -0.5),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
            ]),
            clock: clock(132.0, ClockDivision::Sixteenth),
            delay: delay(0.28, DelaySync::Eighth, 0.5, 0.5),
            reverb: reverb(0.18, 0.45, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Blues),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(0),
                note(3).slide(),
                REST,
                note(5),
                note(6).slide(),
                note(7).lasting(6),
                REST,
                note(10).accent(),
                REST,
                note(12).slide(),
                note(10),
                note(7).slide(),
                REST,
                note(5),
                note(3).slide(),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Eighth,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 40, -20, 70, 10],
                },
                Lane {
                    target: ParamId::Mod2Amount,
                    amount: 30,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 100, -50],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Lead/054-LEAD-Metal Bow",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        scrape: 0.8,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.55, 0.25, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    modal: PositionModel {
                        strike: 0.6,
                        ..ResonatorModels::DEFAULT.modal
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Modal, 0.12, 0.45, 0.42, 0.68)
            },
            play: glide(0.22, 0.6),
            lfo: lfo(0.7, LfoWaveform::Triangle, false),
            lfo2: lfo(0.09, LfoWaveform::Triangle, false),
            envelope: envelope(0.55, 0.7, 0.8, 0.65),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.5),
                route(ModSource::Lfo, ModDestination::Pitch, 0.12),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.08),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.25),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.35,
                ),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(78.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::Half, 0.4, 0.45),
            reverb: reverb(0.35, 0.7, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Locrian),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(12),
                REST,
                REST,
                note(3).slide().lasting(4),
                note(1).lasting(12),
                REST,
                REST,
                note(6).slide().lasting(4),
                note(5).lasting(14),
                REST,
                REST,
                REST,
                note(3).lasting(6),
                REST,
                note(1).slide().lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterLevel,
                    amount: 20,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -40, 20, -20, 40],
                },
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 25,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-30, 30, 0],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Mallet/055-MALLET-Wood Blocks",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    mallet: MalletModel { weight: -0.6 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Mallet, 0.55, 0.6, 0.0, 1.0)
            },
            resonator: resonator(ResonatorEngine::Modal, 0.62, 0.45, 0.55, 1.0),
            play: glide(0.0, 0.7),
            lfo: lfo(0.3, LfoWaveform::SampleAndHold, true),
            lfo2: lfo(0.2, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.35, 0.0, 0.3),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.4),
                route(ModSource::Envelope2, ModDestination::Pitch, 0.3),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(ModSource::ModWheel, ModDestination::ExciterShape, -0.6),
            ]),
            clock: clock(112.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::EighthTriplet, 0.35, 0.5),
            reverb: reverb(0.2, 0.35, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: None,
            root: 72,
            every: NoteValue::Sixteenth,
            swing: 58,
            notes: &[
                note(0).accent(),
                REST,
                note(7).soft(),
                note(0),
                REST,
                note(12),
                REST,
                note(5).soft(),
                note(0).accent(),
                note(7).soft().sometimes(60),
                REST,
                note(0),
                note(12).accent(),
                REST,
                note(5),
                note(7).repeated(2).sometimes(70),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 40,
                    every: NoteValue::Eighth,
                    glide: false,
                    direction: Direction::Random,
                    values: &[0, -60, 40, 80, -20],
                },
                Lane {
                    target: ParamId::ExciterShape,
                    amount: 50,
                    every: NoteValue::Quarter,
                    glide: false,
                    direction: Direction::Random,
                    values: &[0, -80, 0, -40],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Mallet/056-MALLET-Bronze Court",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    mallet: MalletModel { weight: 0.6 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Mallet, 0.6, 1.0, 0.7, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    comb: CombModel {
                        tuning: -0.6,
                        ..ResonatorModels::DEFAULT.comb
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Comb, 0.7, 0.65, 0.12, 1.0)
            },
            play: poly(PlayPatch {
                unison_voices: 2,
                unison_detune: 0.2,
                voice_spread: 1.0,
                ..glide(0.0, 0.2)
            }),
            lfo: lfo(0.09, LfoWaveform::Triangle, false),
            lfo2: lfo(0.66, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.65, 0.0, 0.6),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorBrightness, 0.2),
                route(ModSource::Lfo2, ModDestination::Level, -0.2),
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.2),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, 0.5),
            ]),
            clock: clock(76.0, ClockDivision::Sixteenth),
            reverb: reverb(0.4, 0.75, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::WholeTone),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(8),
                note(4).soft(),
                note(10),
                REST,
                note(6),
                note(2).soft(),
                note(8),
                note(-2).accent(),
                note(6),
                note(4).soft(),
                REST,
                note(10),
                note(8).soft(),
                note(4),
                note(2),
            ],
            also: &[&[
                note(-12).lasting(8),
                REST,
                REST,
                REST,
                REST,
                REST,
                REST,
                REST,
                note(-14).lasting(8),
                REST,
                REST,
                REST,
                REST,
                REST,
                REST,
                REST,
            ]],
            lanes: &[Lane {
                target: ParamId::ResonatorBrightness,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 40, -30, 20],
            }],
        },
    },
    FactoryPatch {
        path: "Mallet/057-MALLET-Glock Drift",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    mallet: MalletModel { weight: -0.3 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Mallet, 0.8, 1.0, 0.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    modal: PositionModel {
                        strike: -0.7,
                        pickup: 0.65,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Modal, 0.72, 0.65, 0.3, 0.7)
            },
            play: poly(glide(0.0, 0.4)),
            lfo: lfo(0.1, LfoWaveform::Triangle, false),
            lfo2: lfo(0.14, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.03),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.25),
            ]),
            clock: clock(88.0, ClockDivision::Sixteenth),
            delay: delay(0.28, DelaySync::QuarterDotted, 0.5, 0.6),
            reverb: reverb(0.35, 0.65, 0.65),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Lydian),
            root: 72,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0),
                REST,
                note(7).soft(),
                REST,
                note(4),
                REST,
                note(11).soft().sometimes(70),
                REST,
                note(2),
                REST,
                note(9).soft(),
                REST,
                note(6).soft().sometimes(50),
                REST,
                note(12),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Quarter,
                    glide: false,
                    direction: Direction::BackAndForth,
                    values: &[0, 50, -30, 20, 70],
                },
                Lane {
                    target: ParamId::ReverbMix,
                    amount: 20,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 50, -30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Pad/058-PAD-Glass Pipes",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    additive: AdditiveModel {
                        odd_even: -0.8,
                        partials: 0.75,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Additive, 0.55, 0.9, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    tube: TubeModel {
                        reed: -0.5,
                        ..ResonatorModels::DEFAULT.tube
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Tube, 0.75, 0.55, 0.3, 0.45)
            },
            play: poly(PlayPatch {
                unison_voices: 2,
                unison_detune: 0.25,
                voice_spread: 1.0,
                ..glide(0.0, 0.35)
            }),
            lfo: lfo(0.14, LfoWaveform::Triangle, false),
            lfo2: lfo(0.08, LfoWaveform::Triangle, false),
            envelope: envelope(0.7, 0.75, 1.0, 0.78),
            envelope2: envelope(0.85, 0.8, 0.4, 0.75),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.8),
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.15),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.12),
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.25),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorStructure,
                    -0.4,
                ),
            ]),
            clock: clock(66.0, ClockDivision::Sixteenth),
            reverb: reverb(0.4, 0.75, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Major),
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                REST,
                REST,
                note(-3).lasting(16),
                REST,
                REST,
                REST,
                note(-5).lasting(16),
                REST,
                REST,
                REST,
                note(-7).lasting(16),
                REST,
                REST,
                REST,
            ],
            also: &[
                &[
                    note(7).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(4).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(2).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(5).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                ],
                &[
                    note(11).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(9).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(7).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(9).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                ],
            ],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-30, 20, 50, -10, 30],
            }],
        },
    },
    FactoryPatch {
        path: "Pad/059-PAD-Night Ocean",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    noise: NoiseModel { density: 0.55 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Noise, 0.4, 0.7, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    modal: PositionModel {
                        pickup: 0.5,
                        ..ResonatorModels::DEFAULT.modal
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Modal, 0.55, 0.45, 0.2, 0.25)
            },
            play: poly(PlayPatch {
                unison_voices: 3,
                unison_detune: 0.4,
                voice_spread: 1.0,
                ..glide(0.0, 0.3)
            }),
            lfo: synced(LfoSyncDivision::Steps32, LfoWaveform::Triangle, false),
            lfo2: lfo(0.06, LfoWaveform::Triangle, false),
            envelope: envelope(0.78, 0.8, 1.0, 0.8),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.85),
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.08),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(60.0, ClockDivision::Quarter),
            delay: delay(0.2, DelaySync::Whole, 0.4, 0.4),
            reverb: reverb(0.45, 0.8, 0.45),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 48,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                REST,
                REST,
                note(-4).lasting(16),
                REST,
                REST,
                REST,
                note(3).lasting(16),
                REST,
                REST,
                REST,
                note(-2).lasting(16),
                REST,
                REST,
                REST,
            ],
            also: &[&[
                note(7).soft().lasting(16),
                REST,
                REST,
                REST,
                note(8).soft().lasting(16),
                REST,
                REST,
                REST,
                note(10).soft().lasting(16),
                REST,
                REST,
                REST,
                note(5).soft().lasting(16),
                REST,
                REST,
                REST,
            ]],
            lanes: &[Lane {
                target: ParamId::ResonatorBrightness,
                amount: 25,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[-30, 10, 40, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Pad/060-PAD-Sparse Clouds",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    wavetable: WavetableModel {
                        bank: WavetableBank::Sparse,
                        detune: 0.55,
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Wavetable, 0.55, 0.3, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    comb: CombModel {
                        polarity: CombPolarity::Negative,
                        tuning: 0.15,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Comb, 0.5, 0.5, 0.45, 0.9)
            },
            play: poly(PlayPatch {
                unison_voices: 2,
                unison_detune: 0.3,
                voice_spread: 1.0,
                ..glide(0.2, 0.35)
            }),
            lfo: lfo(0.07, LfoWaveform::Triangle, false),
            lfo2: lfo(0.19, LfoWaveform::Triangle, false),
            envelope: envelope(0.72, 0.75, 1.0, 0.8),
            envelope2: envelope(0.9, 0.85, 0.5, 0.75),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.8),
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.5),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.25),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorStructure,
                    0.06,
                ),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.3),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(70.0, ClockDivision::Sixteenth),
            delay: delay(0.22, DelaySync::HalfDotted, 0.45, 0.5),
            reverb: reverb(0.4, 0.72, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MajorPentatonic),
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(14),
                REST,
                REST,
                REST,
                note(2).lasting(14),
                REST,
                REST,
                REST,
                note(-3).lasting(14),
                REST,
                REST,
                REST,
                note(-5).lasting(14),
                REST,
                REST,
                REST,
            ],
            also: &[
                &[
                    note(9).soft().lasting(14),
                    REST,
                    REST,
                    REST,
                    note(9).soft().lasting(14),
                    REST,
                    REST,
                    REST,
                    note(4).soft().lasting(14),
                    REST,
                    REST,
                    REST,
                    note(4).soft().lasting(14),
                    REST,
                    REST,
                    REST,
                ],
                &[
                    REST,
                    REST,
                    note(16).soft().lasting(8),
                    REST,
                    REST,
                    REST,
                    note(14).soft().lasting(8),
                    REST,
                    REST,
                    REST,
                    note(12).soft().lasting(8),
                    REST,
                    REST,
                    REST,
                    note(9).soft().lasting(8),
                    REST,
                ],
            ],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 30,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 60, -40],
            }],
        },
    },
    FactoryPatch {
        path: "Pad/061-PAD-Bow Ensemble",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        scrape: 0.3,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.5, 0.05, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        pickup: 0.2,
                        ..ResonatorModels::DEFAULT.string
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.03, 0.55, 0.28, 0.48)
            },
            play: poly(PlayPatch {
                unison_voices: 4,
                unison_detune: 0.3,
                voice_spread: 1.0,
                ..glide(0.1, 0.4)
            }),
            lfo: lfo(0.68, LfoWaveform::Triangle, false),
            lfo2: lfo(0.08, LfoWaveform::Triangle, false),
            envelope: envelope(0.66, 0.75, 0.9, 0.75),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.75),
                route(ModSource::Lfo, ModDestination::Pitch, 0.09),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.15),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
            ]),
            clock: clock(72.0, ClockDivision::Sixteenth),
            reverb: reverb(0.35, 0.65, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                REST,
                REST,
                note(-2).lasting(16),
                REST,
                REST,
                REST,
                note(-4).lasting(16),
                REST,
                REST,
                REST,
                note(-5).lasting(8),
                REST,
                note(-1).lasting(8),
                REST,
            ],
            also: &[
                &[
                    note(3).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(2).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(0).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(2).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                ],
                &[
                    note(7).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(5).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(7).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                    note(7).soft().lasting(16),
                    REST,
                    REST,
                    REST,
                ],
            ],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 20,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[-20, 20, 50, 0],
                },
                Lane {
                    target: ParamId::ResonatorLevel,
                    amount: 15,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -40, 30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Pad/062-PAD-High Halo",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    additive: AdditiveModel {
                        odd_even: 0.4,
                        ..ExciterModels::DEFAULT.additive
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Additive, 0.7, 0.7, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    filter: FilterModel {
                        mode: FilterMode::High,
                        ..ResonatorModels::DEFAULT.filter
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Filter, 0.6, 0.7, 0.35, 0.36)
            },
            play: poly(PlayPatch {
                unison_voices: 2,
                unison_detune: 0.35,
                voice_spread: 1.0,
                ..glide(0.25, 0.35)
            }),
            lfo: lfo(0.1, LfoWaveform::ReverseSaw, false),
            lfo2: lfo(0.17, LfoWaveform::Triangle, false),
            envelope: envelope(0.74, 0.75, 1.0, 0.8),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.8),
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.25),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.3),
                route(ModSource::Lfo2, ModDestination::ExciterShape, 0.2),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorBrightness,
                    -0.4,
                ),
            ]),
            clock: clock(64.0, ClockDivision::Sixteenth),
            delay: delay(0.25, DelaySync::QuarterDotted, 0.5, 0.55),
            reverb: reverb(0.45, 0.78, 0.65),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Lydian),
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(14),
                REST,
                REST,
                REST,
                note(2).lasting(14),
                REST,
                REST,
                REST,
                note(-1).lasting(14),
                REST,
                REST,
                REST,
                note(-3).lasting(14),
                REST,
                REST,
                REST,
            ],
            also: &[&[
                note(7).soft().lasting(14),
                REST,
                REST,
                REST,
                note(6).soft().lasting(14),
                REST,
                REST,
                REST,
                note(6).soft().lasting(14),
                REST,
                REST,
                REST,
                note(4).soft().lasting(14),
                REST,
                REST,
                REST,
            ]],
            lanes: &[Lane {
                target: ParamId::ResonatorStructure,
                amount: 30,
                every: NoteValue::Whole,
                glide: true,
                direction: Direction::BackAndForth,
                values: &[0, 40, 80, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Pad/063-PAD-Vowel Bloom",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    wavetable: WavetableModel {
                        detune: 0.4,
                        ..ExciterModels::DEFAULT.wavetable
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Wavetable, 0.6, 0.15, 1.0, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    modal: PositionModel {
                        strike: -0.2,
                        ..ResonatorModels::DEFAULT.modal
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Modal, 0.06, 0.45, 0.55, 0.47)
            },
            play: poly(PlayPatch {
                unison_voices: 3,
                unison_detune: 0.4,
                voice_spread: 1.0,
                ..glide(0.3, 0.42)
            }),
            lfo: synced(LfoSyncDivision::Steps16, LfoWaveform::Triangle, false),
            lfo2: lfo(0.13, LfoWaveform::Triangle, false),
            envelope: envelope(0.68, 0.75, 1.0, 0.76),
            envelope2: envelope(0.88, 0.85, 0.6, 0.75),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.7),
                route(ModSource::Envelope2, ModDestination::ExciterShape, 0.25),
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.2),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.25),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.03),
                route(ModSource::ModWheel, ModDestination::ExciterShape, 0.4),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.3),
            ]),
            clock: clock(76.0, ClockDivision::Sixteenth),
            delay: delay(0.18, DelaySync::Quarter, 0.35, 0.45),
            reverb: reverb(0.35, 0.68, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Dorian),
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(14),
                REST,
                REST,
                REST,
                note(5).lasting(14),
                REST,
                REST,
                REST,
                note(-2).lasting(14),
                REST,
                REST,
                REST,
                note(3).lasting(14),
                REST,
                REST,
                REST,
            ],
            also: &[&[
                note(7).soft().lasting(14),
                REST,
                REST,
                REST,
                note(9).soft().lasting(14),
                REST,
                REST,
                REST,
                note(5).soft().lasting(14),
                REST,
                REST,
                REST,
                note(10).soft().lasting(14),
                REST,
                REST,
                REST,
            ]],
            lanes: &[Lane {
                target: ParamId::ExciterShape,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, 30, 60, 20, -20],
            }],
        },
    },
    FactoryPatch {
        path: "Pluck/064-PLUCK-Sweep Harp",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    wavetable: WavetableModel {
                        bank: WavetableBank::Sweep,
                        ..ExciterModels::DEFAULT.wavetable
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Wavetable, 0.75, 0.4, 0.05, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        strike: -0.6,
                        pickup: 0.15,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.05, 0.65, 0.22, 0.59)
            },
            play: poly(glide(0.0, 0.2)),
            lfo: lfo(0.08, LfoWaveform::Triangle, false),
            lfo2: lfo(0.12, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.5),
                route(ModSource::Lfo2, ModDestination::ResonatorBrightness, 0.25),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, 0.4),
            ]),
            clock: clock(104.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::EighthDotted, 0.4, 0.55),
            reverb: reverb(0.3, 0.6, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::MajorPentatonic),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(4),
                note(7),
                note(9),
                note(12),
                note(16),
                note(19),
                REST,
                note(21).accent(),
                note(19),
                note(16),
                note(12),
                note(9),
                note(7),
                note(4),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterShape,
                    amount: 40,
                    every: NoteValue::Half,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 40, -40, 80],
                },
                Lane {
                    target: ParamId::ResonatorBrightness,
                    amount: 20,
                    every: NoteValue::Quarter,
                    glide: false,
                    direction: Direction::Random,
                    values: &[0, -40, 30, 50],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Pluck/065-PLUCK-Drone Sitar",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    noise: NoiseModel { density: 0.8 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Noise, 0.75, 0.6, 0.35, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    comb: CombModel {
                        tuning: 0.55,
                        ..ResonatorModels::DEFAULT.comb
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Comb, 0.99, 0.55, 0.2, 1.0)
            },
            play: glide(0.08, 0.25),
            lfo: lfo(0.62, LfoWaveform::Triangle, true),
            lfo2: lfo(0.1, LfoWaveform::Triangle, false),
            envelope: envelope(0.0, 0.68, 0.0, 0.6),
            envelope2: envelope(0.0, 0.5, 0.0, 0.45),
            modulation: routes(&[
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::Envelope2, ModDestination::Pitch, -0.3),
                route(ModSource::Lfo, ModDestination::Pitch, 0.1),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, -0.04),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
            ]),
            clock: clock(92.0, ClockDivision::Sixteenth),
            delay: delay(0.18, DelaySync::Eighth, 0.4, 0.45),
            reverb: reverb(0.25, 0.55, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::HalfWhole),
            root: 48,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent().lasting(6),
                REST,
                note(12),
                note(10).slide(),
                REST,
                note(7),
                REST,
                note(6),
                note(7).slide().lasting(4),
                REST,
                note(3).soft(),
                note(4).slide(),
                REST,
                note(1),
                note(0).lasting(6),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 30,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 40, -30, 60],
                },
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 20,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -50, 30],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Pluck/066-PLUCK-Tap Steps",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    fm: FmModel {
                        fine: -0.35,
                        ..ExciterModels::DEFAULT.fm
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Fm, 0.5, 0.5, 0.05, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    string: PositionModel {
                        strike: 0.3,
                        ..ResonatorModels::DEFAULT.string
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::String, 0.45, 0.6, 0.42, 0.7)
            },
            play: glide(0.0, 0.55),
            lfo: lfo(0.24, LfoWaveform::SampleAndHold, false),
            lfo2: lfo(0.11, LfoWaveform::Triangle, false),
            envelope2: envelope(0.0, 0.44, 0.0, 0.4),
            modulation: routes(&[
                route(ModSource::Envelope2, ModDestination::ExciterColour, 0.3),
                route(ModSource::Lfo, ModDestination::ResonatorBrightness, 0.2),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.2),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.4),
            ]),
            clock: clock(100.0, ClockDivision::Sixteenth),
            delay: delay(0.3, DelaySync::Quarter, 0.45, 0.5),
            reverb: reverb(0.25, 0.55, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::KeyStep,
            scale: Some(ScaleKind::Minor),
            root: 60,
            every: NoteValue::Sixteenth,
            swing: 50,
            notes: &[
                note(0).accent(),
                note(3),
                note(7),
                note(10),
                note(12).accent(),
                note(10),
                note(7),
                note(3),
                note(-2).accent(),
                note(2),
                note(5),
                note(9),
                note(10).accent(),
                note(9),
                note(5),
                note(2),
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 35,
                    every: NoteValue::Sixteenth,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[0, 30, -20, 60, -40, 10],
                },
                Lane {
                    target: ParamId::DelayMix,
                    amount: 30,
                    every: NoteValue::Sixteenth,
                    glide: false,
                    direction: Direction::Forward,
                    values: &[-60, -60, -60, 80, -60],
                },
            ],
        },
    },
    FactoryPatch {
        path: "Wind/067-WIND-Soft Horn",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    saw: SawModel {
                        width: 0.15,
                        ..ExciterModels::DEFAULT.saw
                    },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Saw, 0.25, 0.12, 0.95, 1.0)
            },
            resonator: resonator(ResonatorEngine::Tube, 0.06, 0.45, 0.3, 0.9),
            play: glide(0.14, 0.65),
            lfo: lfo(0.71, LfoWaveform::Triangle, false),
            lfo2: lfo(0.18, LfoWaveform::Triangle, false),
            envelope: envelope(0.55, 0.65, 0.7, 0.55),
            envelope2: envelope(0.6, 0.7, 0.5, 0.55),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.25),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorBrightness,
                    0.2,
                ),
                route(ModSource::Lfo, ModDestination::Pitch, 0.1),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.05),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.25),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.15),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.2),
            ]),
            clock: clock(88.0, ClockDivision::Sixteenth),
            reverb: reverb(0.32, 0.6, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::Major),
            root: 48,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(6),
                REST,
                note(4),
                note(7).lasting(10),
                REST,
                REST,
                note(5).slide(),
                note(4).lasting(6),
                REST,
                note(2),
                note(0).lasting(6),
                REST,
                note(2).slide().lasting(4),
                note(4).slide().lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterColour,
                amount: 25,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[-20, 20, 50, 0],
            }],
        },
    },
    FactoryPatch {
        path: "Wind/068-WIND-Stiff Whisper",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.55, 1.0, 0.85, 1.0),
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    tube: TubeModel {
                        breath: 0.8,
                        reed: 0.7,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Tube, 0.9, 0.55, 0.3, 1.0)
            },
            play: glide(0.18, 0.55),
            lfo: lfo(0.7, LfoWaveform::Triangle, false),
            lfo2: lfo(0.11, LfoWaveform::Triangle, false),
            envelope: envelope(0.62, 0.7, 0.8, 0.62),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::Level, 0.5),
                route(ModSource::Lfo, ModDestination::Pitch, 0.11),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.1),
                route(ModSource::Lfo2, ModDestination::ExciterColour, 0.2),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.35,
                ),
                route(ModSource::ModWheel, ModDestination::ExciterContour, 0.15),
            ]),
            clock: clock(80.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::QuarterDotted, 0.4, 0.45),
            reverb: reverb(0.35, 0.65, 0.55),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: Some(ScaleKind::HarmonicMinor),
            root: 60,
            every: NoteValue::Eighth,
            swing: 50,
            notes: &[
                note(0).lasting(10),
                REST,
                REST,
                note(-1).slide(),
                note(0).lasting(6),
                REST,
                note(3).lasting(6),
                REST,
                note(5).lasting(12),
                REST,
                REST,
                note(7).slide().lasting(4),
                note(8).slide().lasting(4),
                note(7).slide().lasting(8),
                REST,
                REST,
            ],
            also: &[],
            lanes: &[Lane {
                target: ParamId::ExciterContour,
                amount: 15,
                every: NoteValue::Half,
                glide: true,
                direction: Direction::Forward,
                values: &[0, -60, 0, 40],
            }],
        },
    },
    FactoryPatch {
        path: "FX/069-FX-Dust Signals",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    noise: NoiseModel { density: 0.8 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Noise, 0.7, 0.3, 0.85, 1.0)
            },
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.5, 0.3, 0.43),
            play: poly(PlayPatch {
                unison_voices: 3,
                unison_detune: 0.5,
                voice_spread: 1.0,
                ..glide(0.0, 0.5)
            }),
            lfo: lfo(0.45, LfoWaveform::SampleAndHold, false),
            lfo2: synced(LfoSyncDivision::Steps6, LfoWaveform::Saw, false),
            envelope: envelope(0.3, 0.7, 0.8, 0.7),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterColour, 0.35),
                route(ModSource::Lfo2, ModDestination::ExciterShape, 0.3),
                route(ModSource::Envelope, ModDestination::ExciterContour, 0.1),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.2),
                route(ModSource::ModWheel, ModDestination::ExciterShape, 0.35),
            ]),
            clock: clock(72.0, ClockDivision::Eighth),
            delay: DelayPatch {
                time: 0.55,
                ..delay(0.45, DelaySync::Off, 0.7, 0.6)
            },
            reverb: reverb(0.45, 0.8, 0.6),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: None,
            root: 60,
            every: NoteValue::Quarter,
            swing: 50,
            notes: &[
                note(0).lasting(12),
                REST,
                REST,
                note(0).sometimes(50),
                REST,
                REST,
                note(0).lasting(8),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::ExciterColour,
                    amount: 45,
                    every: NoteValue::Eighth,
                    glide: false,
                    direction: Direction::Random,
                    values: &[0, 60, -40, 90, -70, 20, 40],
                },
                Lane {
                    target: ParamId::DelayMix,
                    amount: 30,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, 50, -40],
                },
                Lane {
                    target: ParamId::ExciterShape,
                    amount: 40,
                    every: NoteValue::Quarter,
                    glide: false,
                    direction: Direction::RandomWalk,
                    values: &[0, 80, 20, 50],
                },
            ],
        },
    },
    FactoryPatch {
        path: "FX/070-FX-Radio Engine",
        patch: Patch {
            exciter: ExciterPatch {
                models: ExciterModels {
                    noise: NoiseModel { density: 0.7 },
                    ..ExciterModels::DEFAULT
                },
                ..exciter(ExciterEngine::Noise, 0.6, 0.3, 0.7, 1.0)
            },
            resonator: ResonatorPatch {
                models: ResonatorModels {
                    filter: FilterModel {
                        mode: FilterMode::Band,
                        drive: 0.55,
                    },
                    ..ResonatorModels::DEFAULT
                },
                ..resonator(ResonatorEngine::Filter, 0.45, 0.55, 0.2, 1.0)
            },
            play: glide(0.4, 0.5),
            lfo: synced(LfoSyncDivision::StepOneHalf, LfoWaveform::ReverseSaw, false),
            lfo2: synced(LfoSyncDivision::Steps16, LfoWaveform::Triangle, false),
            envelope2: envelope(0.8, 0.8, 0.5, 0.7),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Level, -0.6),
                route(ModSource::Lfo2, ModDestination::Pitch, 0.5),
                route(ModSource::Lfo2, ModDestination::ResonatorStructure, 0.35),
                route(
                    ModSource::Envelope2,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::ModWheel, ModDestination::ResonatorDamping, -0.2),
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorStructure,
                    0.4,
                ),
            ]),
            clock: clock(110.0, ClockDivision::Sixteenth),
            delay: delay(0.25, DelaySync::SixteenthDotted, 0.65, 0.5),
            reverb: reverb(0.3, 0.7, 0.5),
            ..Patch::DEFAULT
        },
        sequence: Sequence {
            run: RunMode::Free,
            scale: None,
            root: 36,
            every: NoteValue::Half,
            swing: 50,
            notes: &[
                note(0).lasting(16),
                REST,
                note(7).slide().lasting(16),
                REST,
                note(-5).slide().lasting(16),
                REST,
                note(2).slide().lasting(16),
                REST,
            ],
            also: &[],
            lanes: &[
                Lane {
                    target: ParamId::LfoRate,
                    amount: 30,
                    every: NoteValue::Quarter,
                    glide: true,
                    direction: Direction::RandomWalk,
                    values: &[0, 40, -40, 80, 20],
                },
                Lane {
                    target: ParamId::ResonatorStructure,
                    amount: 35,
                    every: NoteValue::Eighth,
                    glide: true,
                    direction: Direction::Random,
                    values: &[0, -30, 50, 10, -60],
                },
                Lane {
                    target: ParamId::Mod1Amount,
                    amount: 40,
                    every: NoteValue::Whole,
                    glide: true,
                    direction: Direction::Forward,
                    values: &[0, -80, 0],
                },
            ],
        },
    },
];

const fn exciter(
    engine: ExciterEngine,
    colour: f32,
    shape: f32,
    contour: f32,
    level: f32,
) -> ExciterPatch {
    ExciterPatch {
        engine,
        colour,
        shape,
        contour,
        level,
        models: ExciterModels::DEFAULT,
    }
}

const fn resonator(
    engine: ResonatorEngine,
    structure: f32,
    brightness: f32,
    damping: f32,
    level: f32,
) -> ResonatorPatch {
    ResonatorPatch {
        engine,
        structure,
        brightness,
        damping,
        level,
        models: ResonatorModels::DEFAULT,
    }
}

/// Glide is only heard between keys that overlap: with any, the patch plays
/// legato.
const fn glide(glide: f32, damper: f32) -> PlayPatch {
    PlayPatch {
        glide,
        legato: glide > 0.0,
        damper,
        ..PlayPatch::DEFAULT
    }
}

/// As `play`, with a voice for each key. A build of one voice plays it mono.
const fn poly(play: PlayPatch) -> PlayPatch {
    PlayPatch {
        mode: PlayMode::Poly,
        ..play
    }
}

const fn lfo(rate: f32, wave: LfoWaveform, key_sync: bool) -> LfoPatch {
    LfoPatch {
        rate,
        wave,
        key_sync,
        ..LfoPatch::DEFAULT
    }
}

/// An LFO that follows the clock.
const fn synced(sync_division: LfoSyncDivision, wave: LfoWaveform, key_sync: bool) -> LfoPatch {
    LfoPatch {
        wave,
        key_sync,
        clock_sync: true,
        sync_division,
        ..LfoPatch::DEFAULT
    }
}

const fn envelope(attack: f32, decay: f32, sustain: f32, release: f32) -> ModEnvelopePatch {
    ModEnvelopePatch {
        attack,
        decay,
        sustain,
        release,
    }
}

const fn route(source: ModSource, destination: ModDestination, amount: f32) -> ModSlot {
    ModSlot {
        enabled: true,
        source,
        destination,
        amount,
    }
}

/// The matrix with `used` in its first routes.
const fn routes(used: &[ModSlot]) -> [ModSlot; MOD_SLOTS] {
    let mut slots = [ModSlot::DEFAULT; MOD_SLOTS];
    let mut index = 0;
    while index < used.len() {
        slots[index] = used[index];
        index += 1;
    }
    slots
}

const fn arp(mode: ArpMode, range: u8) -> ArpPatch {
    ArpPatch {
        enabled: true,
        mode,
        range,
        ..ArpPatch::DEFAULT
    }
}

const fn clock(bpm: f32, divide: ClockDivision) -> ClockPatch {
    ClockPatch { bpm, divide }
}

const fn delay(mix: f32, sync: DelaySync, feedback: f32, tone: f32) -> DelayPatch {
    DelayPatch {
        mix,
        sync,
        feedback,
        tone,
        ..DelayPatch::DEFAULT
    }
}

const fn reverb(mix: f32, decay: f32, tone: f32) -> ReverbPatch {
    ReverbPatch { mix, decay, tone }
}
