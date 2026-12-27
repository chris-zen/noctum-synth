//! The factory patches: sounds that come with the instrument, for a host to put
//! in its library's read-only factory folder or to hold in flash.
//!
//! None has the arpeggiator on Hold, so that every one of them falls silent
//! when the keys are up.

use synth_core::{arp::ArpMode, dsp::lfo::LfoWaveform, tempo::ClockDivision};

use crate::{
    models::{ExciterModels, ResonatorModels},
    patch::{
        ArpPatch, ClockPatch, DelayPatch, DelaySync, ExciterEngine, ExciterPatch, LfoPatch,
        MOD_SLOTS, ModDestination, ModEnvelopePatch, ModSlot, ModSource, Patch, PlayPatch,
        ResonatorEngine, ResonatorPatch, ReverbPatch,
    },
};

/// A sound that comes with the instrument.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FactoryPatch {
    /// Its folder and name, with `/` between them.
    pub path: &'static str,
    pub patch: Patch,
}

impl FactoryPatch {
    /// The name without the folder.
    pub fn name(&self) -> &'static str {
        self.path.rsplit('/').next().unwrap_or(self.path)
    }
}

/// Every factory patch, folder by folder.
pub static FACTORY_PATCHES: [FactoryPatch; 22] = [
    FactoryPatch {
        path: "Bass/Round Bass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.5, 0.0, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.1, 0.45, 0.42, 0.85),
            modulation: routes(&[route(
                ModSource::Velocity,
                ModDestination::ResonatorBrightness,
                0.2,
            )]),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Bass/Rubber Bass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.25, 1.0, 0.7, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.0, 0.45, 0.4, 1.0),
            play: glide(0.2, 0.62),
            envelope: envelope(0.0, 0.57, 0.0, 0.4),
            modulation: routes(&[
                route(ModSource::Envelope, ModDestination::ExciterColour, 0.45),
                route(ModSource::Velocity, ModDestination::ExciterColour, 0.12),
            ]),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Lead/Glide Lead",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.65, 0.15, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.2, 0.55, 0.35, 0.72),
            play: glide(0.25, 0.7),
            lfo: lfo(0.74, LfoWaveform::Triangle, true),
            envelope: envelope(0.0, 0.7, 0.2, 0.5),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.18),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.25,
                ),
                route(ModSource::ModWheel, ModDestination::ResonatorStructure, 0.5),
            ]),
            delay: delay(0.25, DelaySync::EighthDotted, 0.4, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Lead/Vowel Lead",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.75, 0.2, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.6, 0.35, 1.0),
            play: glide(0.15, 0.62),
            lfo: lfo(0.45, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.15),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.3),
                route(ModSource::ModWheel, ModDestination::ExciterShape, 0.6),
            ]),
            delay: delay(0.2, DelaySync::Quarter, 0.35, 0.5),
            reverb: reverb(0.2, 0.45, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Wind/Hollow Reed",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.6, 1.0, 0.75, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 0.5, 0.6, 0.25, 1.0),
            modulation: routes(&[
                route(
                    ModSource::Aftertouch,
                    ModDestination::ResonatorBrightness,
                    0.3,
                ),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.3),
            ]),
            reverb: reverb(0.2, 0.45, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Wind/Breath Flute",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.5, 1.0, 0.8, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 0.0, 0.45, 0.3, 1.0),
            lfo: lfo(0.72, LfoWaveform::Triangle, true),
            envelope: envelope(0.65, 0.6, 1.0, 0.4),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Pitch, 0.15),
                route(
                    ModSource::Envelope,
                    ModDestination::ResonatorBrightness,
                    0.15,
                ),
            ]),
            reverb: reverb(0.3, 0.55, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Keys/Tine Keys",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.4, 1.0, 0.2, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.0, 0.55, 0.3, 0.67),
            play: glide(0.0, 0.75),
            modulation: routes(&[route(
                ModSource::Velocity,
                ModDestination::ExciterColour,
                0.25,
            )]),
            reverb: reverb(0.18, 0.45, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Keys/Stiff Piano",
        patch: Patch {
            exciter: exciter(ExciterEngine::Additive, 0.7, 0.85, 0.15, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.35, 0.6, 0.25, 0.74),
            play: glide(0.0, 0.7),
            reverb: reverb(0.15, 0.45, 0.6),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Keys/Soft Organ",
        patch: Patch {
            exciter: exciter(ExciterEngine::Additive, 0.55, 1.0, 1.0, 1.0),
            resonator: resonator(ResonatorEngine::Dry, 0.0, 0.6, 0.35, 1.0),
            lfo: lfo(0.75, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::Level, 0.2),
                route(ModSource::ModWheel, ModDestination::ExciterColour, 0.35),
            ]),
            reverb: reverb(0.25, 0.5, 0.5),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Keys/Pulse Clav",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.75, 0.43, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.0, 0.6, 0.5, 1.0),
            play: glide(0.0, 0.85),
            modulation: routes(&[route(
                ModSource::Velocity,
                ModDestination::ResonatorBrightness,
                0.25,
            )]),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Pluck/Nylon Pluck",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.55, 0.9, 0.12, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.0, 0.55, 0.3, 1.0),
            play: glide(0.0, 0.55),
            reverb: reverb(0.15, 0.4, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Pluck/Chorus Harp",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.65, 0.8, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.25, 0.6, 0.2, 0.8),
            play: glide(0.0, 0.45),
            reverb: reverb(0.25, 0.55, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Mallet/Marimba",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.4, 0.9, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.33, 0.45, 0.5, 1.0),
            play: glide(0.0, 0.5),
            modulation: routes(&[route(
                ModSource::Velocity,
                ModDestination::ExciterColour,
                0.2,
            )]),
            reverb: reverb(0.18, 0.4, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Mallet/Rolled Bar",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.5, 0.8, 0.85, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.33, 0.5, 0.35, 0.7),
            modulation: routes(&[
                route(ModSource::ModWheel, ModDestination::ExciterContour, -0.6),
                route(ModSource::Aftertouch, ModDestination::ExciterColour, 0.3),
            ]),
            reverb: reverb(0.25, 0.5, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Mallet/Temple Bell",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.6, 1.0, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.9, 0.65, 0.12, 1.0),
            play: glide(0.0, 0.2),
            reverb: reverb(0.35, 0.65, 0.6),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Mallet/Octave Pan",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.7, 1.0, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 1.0, 0.6, 0.3, 1.0),
            play: glide(0.0, 0.55),
            delay: delay(0.22, DelaySync::Eighth, 0.35, 0.5),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Pad/Bowed Glass",
        patch: Patch {
            exciter: exciter(ExciterEngine::Wavetable, 0.5, 0.05, 0.9, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.0, 0.55, 0.15, 0.6),
            play: glide(0.2, 0.35),
            lfo: lfo(0.35, LfoWaveform::Triangle, false),
            envelope: envelope(0.7, 0.6, 1.0, 0.7),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ExciterShape, 0.2),
                route(ModSource::Envelope, ModDestination::Level, 0.8),
            ]),
            reverb: reverb(0.45, 0.7, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Pad/Slow Sweep",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.8, 0.0, 1.0, 1.0),
            resonator: resonator(ResonatorEngine::Filter, 0.3, 0.75, 0.75, 0.38),
            play: glide(0.3, 0.4),
            lfo: lfo(0.2, LfoWaveform::Triangle, false),
            modulation: routes(&[
                route(ModSource::Lfo, ModDestination::ResonatorStructure, 0.35),
                route(
                    ModSource::ModWheel,
                    ModDestination::ResonatorBrightness,
                    0.35,
                ),
            ]),
            delay: delay(0.2, DelaySync::Half, 0.45, 0.45),
            reverb: reverb(0.35, 0.65, 0.5),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Arp/String Run",
        patch: Patch {
            exciter: exciter(ExciterEngine::Saw, 0.65, 0.0, 0.1, 1.0),
            resonator: resonator(ResonatorEngine::String, 0.0, 0.55, 0.45, 0.53),
            arp: arp(ArpMode::Up, 2),
            clock: clock(112.0, ClockDivision::Sixteenth),
            delay: delay(0.28, DelaySync::EighthDotted, 0.45, 0.5),
            reverb: reverb(0.15, 0.45, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Arp/Glass Steps",
        patch: Patch {
            exciter: exciter(ExciterEngine::Fm, 0.45, 0.25, 0.15, 1.0),
            resonator: resonator(ResonatorEngine::Modal, 0.33, 0.5, 0.45, 1.0),
            play: glide(0.0, 0.6),
            arp: arp(ArpMode::UpDown, 2),
            clock: clock(96.0, ClockDivision::Eighth),
            reverb: reverb(0.35, 0.6, 0.6),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Arp/Random Drops",
        patch: Patch {
            exciter: exciter(ExciterEngine::Mallet, 0.65, 1.0, 0.0, 1.0),
            resonator: resonator(ResonatorEngine::Tube, 1.0, 0.55, 0.45, 0.85),
            lfo: lfo(0.62, LfoWaveform::SampleAndHold, true),
            modulation: routes(&[route(
                ModSource::Lfo,
                ModDestination::ResonatorBrightness,
                0.3,
            )]),
            arp: arp(ArpMode::Random, 3),
            clock: clock(100.0, ClockDivision::Eighth),
            delay: delay(0.3, DelaySync::Quarter, 0.45, 0.55),
            reverb: reverb(0.3, 0.55, 0.55),
            ..Patch::DEFAULT
        },
    },
    FactoryPatch {
        path: "Arp/Comb Pulse",
        patch: Patch {
            exciter: exciter(ExciterEngine::Noise, 0.75, 0.8, 0.2, 1.0),
            resonator: resonator(ResonatorEngine::Comb, 0.75, 0.55, 0.4, 1.0),
            play: glide(0.0, 0.7),
            arp: arp(ArpMode::Assign, 1),
            clock: clock(124.0, ClockDivision::Sixteenth),
            delay: delay(0.2, DelaySync::EighthDotted, 0.35, 0.5),
            ..Patch::DEFAULT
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
