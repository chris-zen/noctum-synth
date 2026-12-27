//! The parameters of the sound: [`ParamId`] in code, [`PARAMS`] for hosts.

use synth_core::{
    arp::ArpMode,
    dsp::lfo::LfoWaveform,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
    tempo::ClockDivision,
};

use crate::patch::{
    BodyEngine, DelaySync, ExciterEngine, MOD_SLOTS, ModDestination, ModSource, lfo_wave_name,
};

/// A parameter that a [`Patch`](crate::Patch) stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamId {
    ExciterEngine,
    ExciterColour,
    ExciterShape,
    ExciterContour,
    ExciterLevel,
    BodyEngine,
    BodyStructure,
    BodyBrightness,
    BodyDamping,
    BodyLevel,
    PlayGlide,
    PlayLegato,
    PlayDamper,
    LfoRate,
    LfoWave,
    LfoSync,
    EnvelopeAttack,
    EnvelopeDecay,
    EnvelopeSustain,
    EnvelopeRelease,
    ArpEnabled,
    ArpMode,
    ArpRange,
    ArpRepeats,
    ArpRelatch,
    ArpHold,
    Bpm,
    ClockDivide,
    DelayMix,
    DelayTime,
    DelaySync,
    DelayFeedback,
    DelayTone,
    ReverbMix,
    ReverbDecay,
    ReverbTone,
    Mod1Source,
    Mod1Destination,
    Mod1Amount,
    Mod2Source,
    Mod2Destination,
    Mod2Amount,
    Mod3Source,
    Mod3Destination,
    Mod3Amount,
    Mod4Source,
    Mod4Destination,
    Mod4Amount,
    Mod5Source,
    Mod5Destination,
    Mod5Amount,
    Mod6Source,
    Mod6Destination,
    Mod6Amount,
    Mod7Source,
    Mod7Destination,
    Mod7Amount,
    Mod8Source,
    Mod8Destination,
    Mod8Amount,
}

/// The source, destination and amount of each route of the matrix.
pub const MOD_SLOT_PARAMS: [[ParamId; 3]; MOD_SLOTS] = {
    let mut slots = [[ParamId::Mod1Source; 3]; MOD_SLOTS];
    let mut index = 0;
    while index < 3 * MOD_SLOTS {
        slots[index / 3][index % 3] = ParamId::ALL[ParamId::Mod1Source as usize + index];
        index += 1;
    }
    slots
};

impl ParamId {
    /// Every parameter in index order.
    pub const ALL: [Self; 60] = [
        Self::ExciterEngine,
        Self::ExciterColour,
        Self::ExciterShape,
        Self::ExciterContour,
        Self::ExciterLevel,
        Self::BodyEngine,
        Self::BodyStructure,
        Self::BodyBrightness,
        Self::BodyDamping,
        Self::BodyLevel,
        Self::PlayGlide,
        Self::PlayLegato,
        Self::PlayDamper,
        Self::LfoRate,
        Self::LfoWave,
        Self::LfoSync,
        Self::EnvelopeAttack,
        Self::EnvelopeDecay,
        Self::EnvelopeSustain,
        Self::EnvelopeRelease,
        Self::ArpEnabled,
        Self::ArpMode,
        Self::ArpRange,
        Self::ArpRepeats,
        Self::ArpRelatch,
        Self::ArpHold,
        Self::Bpm,
        Self::ClockDivide,
        Self::DelayMix,
        Self::DelayTime,
        Self::DelaySync,
        Self::DelayFeedback,
        Self::DelayTone,
        Self::ReverbMix,
        Self::ReverbDecay,
        Self::ReverbTone,
        Self::Mod1Source,
        Self::Mod1Destination,
        Self::Mod1Amount,
        Self::Mod2Source,
        Self::Mod2Destination,
        Self::Mod2Amount,
        Self::Mod3Source,
        Self::Mod3Destination,
        Self::Mod3Amount,
        Self::Mod4Source,
        Self::Mod4Destination,
        Self::Mod4Amount,
        Self::Mod5Source,
        Self::Mod5Destination,
        Self::Mod5Amount,
        Self::Mod6Source,
        Self::Mod6Destination,
        Self::Mod6Amount,
        Self::Mod7Source,
        Self::Mod7Destination,
        Self::Mod7Amount,
        Self::Mod8Source,
        Self::Mod8Destination,
        Self::Mod8Amount,
    ];

    /// The route of the matrix that the parameter is of, from 0, and which of
    /// its three it is.
    pub(crate) fn mod_slot(self) -> Option<(usize, usize)> {
        let index = (self as usize).checked_sub(Self::Mod1Source as usize)?;
        Some((index / 3, index % 3))
    }

    pub const fn index(self) -> ParamIndex {
        ParamIndex(self as u16)
    }

    /// The parameter `index` stands for, or `None` if there is none.
    pub fn from_index(index: ParamIndex) -> Option<Self> {
        Self::ALL.get(index.position()).copied()
    }

    pub fn spec(self) -> &'static ParamSpec {
        &SPECS[self.index().position()]
    }
}

impl From<ParamId> for ParamIndex {
    fn from(id: ParamId) -> Self {
        id.index()
    }
}

/// Every [`ParamId`], described for hosts.
pub static PARAMS: ParamTable = ParamTable::new(&SPECS);

static SPECS: [ParamSpec; ParamId::ALL.len()] = with_slots([
    choice(
        ParamId::ExciterEngine,
        "exciter_engine",
        "Exciter",
        EXCITER,
        ExciterEngine::ALL.len(),
        |index| ExciterEngine::ALL[index].name(),
        "The engine that sets the body in motion.",
    ),
    amount(
        ParamId::ExciterColour,
        "exciter_colour",
        "Colour",
        EXCITER,
        "Brightness of the excitation, from little but the note to boosted treble. Mallet: from soft to hard, a shorter blow. FM: the index, from a sine to many partials. Additive: the same response as the saw's lowpass and boost, partial by partial.",
    ),
    amount(
        ParamId::ExciterShape,
        "exciter_shape",
        "Shape",
        EXCITER,
        "Saw: from saw to triangle. Noise: from sparse dust to white noise. Mallet: from a rough head that crackles to a smooth one. FM: the ratio of the two operators, from clangorous (1.41, 3.5) over 3 and 2 to 1. Wavetable: from glass over two vowels, a narrow pulse, an organ, a near sine and a square to a saw. Additive: from partials stretched far apart, as a bell's, to harmonic ones.",
    ),
    amount(
        ParamId::ExciterContour,
        "exciter_contour",
        "Contour",
        EXCITER,
        "From a short burst (pluck, strike) to a sound that lasts while the key is held (bow, breath). Mallet: from one blow over more and more bounces to a roll while the key is held.",
    ),
    amount(
        ParamId::ExciterLevel,
        "exciter_level",
        "Exciter Level",
        EXCITER,
        "How hard the exciter drives the body; a string driven hard compresses.",
    ),
    choice(
        ParamId::BodyEngine,
        "body_engine",
        "Body",
        BODY,
        BodyEngine::ALL.len(),
        |index| BodyEngine::ALL[index].name(),
        "The engine that resonates; Dry passes the exciter through.",
    ),
    amount(
        ParamId::BodyStructure,
        "body_structure",
        "Structure",
        BODY,
        "String: from flexible to stiff. Modal: from string through bar and drum skin to plate. Filter: takes the second resonance from the octave up over the harmonics. Comb: takes the second comb from unison over a slow beat, a minor third and a fifth to the octave. Tube: from a bore that widens over a straight one, with odd partials only, to one that narrows and is hollow; between those the partials are not harmonic. With all but the filter and the tube, the saw, FM, wavetable and additive exciters also scrape more, to reach partials that are not harmonic.",
    ),
    amount(
        ParamId::BodyBrightness,
        "body_brightness",
        "Brightness",
        BODY,
        "How strongly and how long the high partials ring. Filter: how much of the second resonance is heard and for how long, and how gentle its slope is.",
    ),
    amount(
        ParamId::BodyDamping,
        "body_damping",
        "Damping",
        BODY,
        "From a ring of 12 seconds to a muted one. Filter: also takes the second resonance from a whistle to a plain lowpass. Tube: with a long noise, from a steady blown tone to mere breath.",
    ),
    amount(
        ParamId::BodyLevel,
        "body_level",
        "Body Level",
        BODY,
        "Level of the body in the output.",
    ),
    amount(
        ParamId::PlayGlide,
        "play_glide",
        "Glide",
        PLAY,
        "Time the pitch takes from one key to the next: none at 0, 2 seconds at 1.",
    ),
    ParamSpec {
        kind: ParamKind::Toggle,
        ..amount(
            ParamId::PlayLegato,
            "play_legato",
            "Legato",
            PLAY,
            "On: a key pressed while another is held changes the pitch without a new strike, and only then does it glide. Off: every key strikes.",
        )
    },
    amount(
        ParamId::PlayDamper,
        "play_damper",
        "Damper",
        PLAY,
        "How soon a released key ends the note: 0 lets the body ring on, 1 chokes it.",
    ),
    amount(
        ParamId::LfoRate,
        "lfo_rate",
        "LFO Rate",
        LFO,
        "Speed of the LFO, from 0.05 to 30 Hz by equal ratios; 0.7 is 4.4 Hz.",
    ),
    choice(
        ParamId::LfoWave,
        "lfo_wave",
        "LFO Wave",
        LFO,
        5,
        |index| lfo_wave_name(LfoWaveform::from_index(index)),
        "Shape of the LFO. Triangle and Random swing both ways, the others from 0 up.",
    ),
    ParamSpec {
        kind: ParamKind::Toggle,
        ..amount(
            ParamId::LfoSync,
            "lfo_sync",
            "LFO Retrigger",
            LFO,
            "On: every strike starts the LFO anew. Off: it runs on from note to note.",
        )
    },
    amount(
        ParamId::EnvelopeAttack,
        "env_attack",
        "Env Attack",
        ENVELOPE,
        "Attack of the modulation envelope, from 1 ms to 10 s by equal ratios.",
    ),
    amount(
        ParamId::EnvelopeDecay,
        "env_decay",
        "Env Decay",
        ENVELOPE,
        "Decay of the modulation envelope to its sustain, from 1 ms to 10 s.",
    ),
    amount(
        ParamId::EnvelopeSustain,
        "env_sustain",
        "Env Sustain",
        ENVELOPE,
        "Where the modulation envelope stays while the key is held.",
    ),
    amount(
        ParamId::EnvelopeRelease,
        "env_release",
        "Env Release",
        ENVELOPE,
        "Release of the modulation envelope after the key, from 1 ms to 10 s.",
    ),
    toggle(
        ParamId::ArpEnabled,
        "arp_enabled",
        "Arpeggiator",
        ARPEGGIATOR,
        "Plays the held keys one after another, a step of clock_divide at bpm each.",
    ),
    choice(
        ParamId::ArpMode,
        "arp_mode",
        "Arp Mode",
        ARPEGGIATOR,
        5,
        |index| arp_mode_name(ArpMode::from_index(index)),
        "Arpeggio note order; Assign plays keys in the order they were pressed.",
    ),
    choice(
        ParamId::ArpRange,
        "arp_range",
        "Arp Range",
        ARPEGGIATOR,
        3,
        |index| ["1 Oct", "2 Oct", "3 Oct"][index.min(2)],
        "Octaves the arpeggio spans.",
    ),
    choice(
        ParamId::ArpRepeats,
        "arp_repeats",
        "Arp Repeats",
        ARPEGGIATOR,
        3,
        |index| ["1x", "2x", "3x"][index.min(2)],
        "Times each arpeggio note plays.",
    ),
    toggle(
        ParamId::ArpRelatch,
        "arp_relatch",
        "Arp Relatch",
        ARPEGGIATOR,
        "A new chord replaces the notes that Hold or the pedal keeps instead of joining them.",
    ),
    toggle(
        ParamId::ArpHold,
        "arp_hold",
        "Arp Hold",
        ARPEGGIATOR,
        "The arpeggio plays on after the keys are released. The sustain pedal does the same while it is down.",
    ),
    ParamSpec {
        kind: ParamKind::Continuous(ParamUnit::Bpm),
        min: 30.0,
        max: 250.0,
        ..amount(
            ParamId::Bpm,
            "bpm",
            "BPM",
            CLOCK,
            "Tempo of the arpeggiator and of a synced delay. While the instrument follows MIDI clock, that sets the tempo.",
        )
    },
    choice(
        ParamId::ClockDivide,
        "clock_divide",
        "Arp Division",
        CLOCK,
        ClockDivision::ALL.len(),
        |index| ClockDivision::from_index(index).name(),
        "Step length of the arpeggiator relative to the beat.",
    ),
    amount(
        ParamId::DelayMix,
        "delay_mix",
        "Delay Mix",
        DELAY,
        "Level of the echoes beside the dry sound; 0 turns the delay off.",
    ),
    amount(
        ParamId::DelayTime,
        "delay_time",
        "Delay Time",
        DELAY,
        "Time of an echo from 20 ms to 2 s by equal ratios; 0.6 is 317 ms. Used when delay_sync is Off.",
    ),
    choice(
        ParamId::DelaySync,
        "delay_sync",
        "Delay Sync",
        DELAY,
        DelaySync::ALL.len(),
        |index| DelaySync::ALL[index].name(),
        "A note value at the tempo takes the place of delay_time; one over 2 s is halved until it fits.",
    ),
    amount(
        ParamId::DelayFeedback,
        "delay_feedback",
        "Delay Feedback",
        DELAY,
        "How much of an echo comes again, up to 0.9 of it.",
    ),
    amount(
        ParamId::DelayTone,
        "delay_tone",
        "Delay Tone",
        DELAY,
        "Lowpass on the echoes, from 500 Hz to 16 kHz by equal ratios: each repeat is darker.",
    ),
    amount(
        ParamId::ReverbMix,
        "reverb_mix",
        "Reverb Mix",
        REVERB,
        "Level of the reverberation beside the dry sound and the echoes; 0 turns the reverb off.",
    ),
    amount(
        ParamId::ReverbDecay,
        "reverb_decay",
        "Reverb Decay",
        REVERB,
        "Time of the tail to fall by 60 dB, from 0.3 to 10 s by equal ratios.",
    ),
    amount(
        ParamId::ReverbTone,
        "reverb_tone",
        "Reverb Tone",
        REVERB,
        "Lowpass in the tail, from 1 to 12 kHz by equal ratios.",
    ),
]);

const SOURCE_DESCRIPTION: &str = "What moves the destination of this route; Off turns the route off. LFO, the modulation Envelope, the key's Velocity, the Mod Wheel (CC 1) or Aftertouch.";
const DESTINATION_DESCRIPTION: &str = "What this route moves: a macro of the exciter (Colour, Shape, Contour) or the body (Structure, Brightness, Damping), the Pitch or the Level.";
const AMOUNT_DESCRIPTION: &str = "How far, from -1 to 1. To a macro: the share of its range that a full source adds. To the pitch: 24 semitones times the cube, so 0.35 is about a semitone and 0.2 a gentle vibrato. To the level: a depth below Body Level; above 0 the source opens it from 1 minus the amount up to full, below 0 the source turns it down.";

const SLOT_KEYS: [[&str; 3]; MOD_SLOTS] = [
    ["mod1_source", "mod1_destination", "mod1_amount"],
    ["mod2_source", "mod2_destination", "mod2_amount"],
    ["mod3_source", "mod3_destination", "mod3_amount"],
    ["mod4_source", "mod4_destination", "mod4_amount"],
    ["mod5_source", "mod5_destination", "mod5_amount"],
    ["mod6_source", "mod6_destination", "mod6_amount"],
    ["mod7_source", "mod7_destination", "mod7_amount"],
    ["mod8_source", "mod8_destination", "mod8_amount"],
];

const SLOT_LABELS: [[&str; 3]; MOD_SLOTS] = [
    ["Mod 1 Source", "Mod 1 Destination", "Mod 1 Amount"],
    ["Mod 2 Source", "Mod 2 Destination", "Mod 2 Amount"],
    ["Mod 3 Source", "Mod 3 Destination", "Mod 3 Amount"],
    ["Mod 4 Source", "Mod 4 Destination", "Mod 4 Amount"],
    ["Mod 5 Source", "Mod 5 Destination", "Mod 5 Amount"],
    ["Mod 6 Source", "Mod 6 Destination", "Mod 6 Amount"],
    ["Mod 7 Source", "Mod 7 Destination", "Mod 7 Amount"],
    ["Mod 8 Source", "Mod 8 Destination", "Mod 8 Amount"],
];

/// `first`, followed by the three parameters of each route of the matrix.
const fn with_slots<const FIRST: usize>(
    first: [ParamSpec; FIRST],
) -> [ParamSpec; ParamId::ALL.len()] {
    assert!(FIRST + 3 * MOD_SLOTS == ParamId::ALL.len());
    let mut specs = [first[0]; ParamId::ALL.len()];
    let mut index = 0;
    while index < FIRST {
        specs[index] = first[index];
        index += 1;
    }
    let mut slot = 0;
    while slot < MOD_SLOTS {
        let [source, destination, depth] = MOD_SLOT_PARAMS[slot];
        let [keys, labels] = [SLOT_KEYS[slot], SLOT_LABELS[slot]];
        specs[source as usize] = choice(
            source,
            keys[0],
            labels[0],
            MODULATION,
            ModSource::ALL.len(),
            |index| ModSource::ALL[index].name(),
            SOURCE_DESCRIPTION,
        );
        specs[destination as usize] = choice(
            destination,
            keys[1],
            labels[1],
            MODULATION,
            ModDestination::ALL.len(),
            |index| ModDestination::ALL[index].name(),
            DESTINATION_DESCRIPTION,
        );
        specs[depth as usize] = ParamSpec {
            kind: ParamKind::Continuous(ParamUnit::Bipolar),
            min: -1.0,
            ..amount(depth, keys[2], labels[2], MODULATION, AMOUNT_DESCRIPTION)
        };
        slot += 1;
    }
    specs
}

const EXCITER: &str = "exciter";
const BODY: &str = "body";
const PLAY: &str = "play";
const LFO: &str = "lfo";
const ENVELOPE: &str = "envelope";
const MODULATION: &str = "modulation";
const ARPEGGIATOR: &str = "arpeggiator";
const CLOCK: &str = "clock";
const DELAY: &str = "delay";
const REVERB: &str = "reverb";

const fn toggle(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        kind: ParamKind::Toggle,
        ..amount(id, key, label, group, description)
    }
}

const fn arp_mode_name(mode: ArpMode) -> &'static str {
    match mode {
        ArpMode::Up => "Up",
        ArpMode::Down => "Down",
        ArpMode::UpDown => "Up-Down",
        ArpMode::Assign => "Assign",
        ArpMode::Random => "Random",
    }
}

const fn amount(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        index: id.index(),
        key,
        label,
        group,
        kind: ParamKind::Continuous(ParamUnit::Amount),
        min: 0.0,
        max: 1.0,
        description,
        hidden: false,
    }
}

const fn choice(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    count: usize,
    name: fn(usize) -> &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        index: id.index(),
        key,
        label,
        group,
        kind: ParamKind::Choice { count, label: name },
        min: 0.0,
        max: (count - 1) as f32,
        description,
        hidden: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_keys_lead_back_to_the_parameter() {
        for id in ParamId::ALL {
            assert_eq!(ParamId::from_index(id.index()), Some(id));
            assert_eq!(PARAMS.from_key(id.spec().key).unwrap().index, id.index());
        }
        let past = ParamIndex(ParamId::ALL.len() as u16);
        assert_eq!(ParamId::from_index(past), None);
    }
}
