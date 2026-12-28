//! The parameters of the sound: [`ParamId`] in code, [`PARAMS`] for hosts.

use noctum_core::{
    arp::ArpMode,
    dsp::lfo::LfoWaveform,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
    tempo::{ClockDivision, LfoSyncDivision},
};

use crate::{
    models::{CombPolarity, FilterMode, WavetableBank},
    patch::{
        DelaySync, ExciterEngine, MOD_SLOTS, ModDestination, ModSource, PlayMode, ResonatorEngine,
        lfo_wave_name,
    },
};

/// A parameter that a [`Patch`](crate::Patch) stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamId {
    ExciterEngine,
    ExciterColour,
    ExciterShape,
    ExciterContour,
    ExciterLevel,
    ResonatorEngine,
    ResonatorStructure,
    ResonatorBrightness,
    ResonatorDamping,
    ResonatorLevel,
    PlayGlide,
    PlayLegato,
    PlayDamper,
    LfoRate,
    LfoWave,
    LfoRetrigger,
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
    LfoClockSync,
    LfoSyncDivision,
    SawScrape,
    SawWidth,
    NoiseDensity,
    MalletWeight,
    FmFine,
    FmFeedback,
    WavetableBank,
    WavetableDetune,
    AdditivePartials,
    AdditiveOddEven,
    StringStrike,
    StringPickup,
    ModalStrike,
    ModalPickup,
    FilterMode,
    FilterDrive,
    CombPolarity,
    CombTuning,
    TubeBreath,
    TubeReed,
    Lfo2Rate,
    Lfo2Wave,
    Lfo2Retrigger,
    Lfo2ClockSync,
    Lfo2SyncDivision,
    Envelope2Attack,
    Envelope2Decay,
    Envelope2Sustain,
    Envelope2Release,
    LfoEnabled,
    Lfo2Enabled,
    Mod1Enabled,
    Mod2Enabled,
    Mod3Enabled,
    Mod4Enabled,
    Mod5Enabled,
    Mod6Enabled,
    Mod7Enabled,
    Mod8Enabled,
    PlayMode,
    UnisonVoices,
    UnisonDetune,
    VoiceSpread,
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

/// The switch of each route of the matrix.
pub const MOD_ENABLED_PARAMS: [ParamId; MOD_SLOTS] = [
    ParamId::Mod1Enabled,
    ParamId::Mod2Enabled,
    ParamId::Mod3Enabled,
    ParamId::Mod4Enabled,
    ParamId::Mod5Enabled,
    ParamId::Mod6Enabled,
    ParamId::Mod7Enabled,
    ParamId::Mod8Enabled,
];

impl ParamId {
    /// The route that the parameter switches, from 0.
    pub(crate) fn mod_enabled(self) -> Option<usize> {
        let index = (self as usize).checked_sub(Self::Mod1Enabled as usize)?;
        (index < MOD_SLOTS).then_some(index)
    }

    /// Every parameter in index order.
    pub const ALL: [Self; 105] = [
        Self::ExciterEngine,
        Self::ExciterColour,
        Self::ExciterShape,
        Self::ExciterContour,
        Self::ExciterLevel,
        Self::ResonatorEngine,
        Self::ResonatorStructure,
        Self::ResonatorBrightness,
        Self::ResonatorDamping,
        Self::ResonatorLevel,
        Self::PlayGlide,
        Self::PlayLegato,
        Self::PlayDamper,
        Self::LfoRate,
        Self::LfoWave,
        Self::LfoRetrigger,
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
        Self::LfoClockSync,
        Self::LfoSyncDivision,
        Self::SawScrape,
        Self::SawWidth,
        Self::NoiseDensity,
        Self::MalletWeight,
        Self::FmFine,
        Self::FmFeedback,
        Self::WavetableBank,
        Self::WavetableDetune,
        Self::AdditivePartials,
        Self::AdditiveOddEven,
        Self::StringStrike,
        Self::StringPickup,
        Self::ModalStrike,
        Self::ModalPickup,
        Self::FilterMode,
        Self::FilterDrive,
        Self::CombPolarity,
        Self::CombTuning,
        Self::TubeBreath,
        Self::TubeReed,
        Self::Lfo2Rate,
        Self::Lfo2Wave,
        Self::Lfo2Retrigger,
        Self::Lfo2ClockSync,
        Self::Lfo2SyncDivision,
        Self::Envelope2Attack,
        Self::Envelope2Decay,
        Self::Envelope2Sustain,
        Self::Envelope2Release,
        Self::LfoEnabled,
        Self::Lfo2Enabled,
        Self::Mod1Enabled,
        Self::Mod2Enabled,
        Self::Mod3Enabled,
        Self::Mod4Enabled,
        Self::Mod5Enabled,
        Self::Mod6Enabled,
        Self::Mod7Enabled,
        Self::Mod8Enabled,
        Self::PlayMode,
        Self::UnisonVoices,
        Self::UnisonDetune,
        Self::VoiceSpread,
    ];

    /// The route of the matrix that the parameter is of, from 0, and which of
    /// its three it is.
    pub(crate) fn mod_slot(self) -> Option<(usize, usize)> {
        let index = (self as usize).checked_sub(Self::Mod1Source as usize)?;
        (index < 3 * MOD_SLOTS).then_some((index / 3, index % 3))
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

static SPECS: [ParamSpec; ParamId::ALL.len()] = with_slots(FIRST_SPECS, LAST_SPECS);

/// The parameters before the routes of the matrix.
const FIRST_SPECS: [ParamSpec; ParamId::Mod1Source as usize] = [
    choice(
        ParamId::ExciterEngine,
        "exciter_engine",
        "Exciter",
        EXCITER,
        ExciterEngine::ALL.len(),
        |index| ExciterEngine::ALL[index].name(),
        "The engine that sets the resonator in motion.",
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
        "How hard the exciter drives the resonator; a string driven hard compresses.",
    ),
    choice(
        ParamId::ResonatorEngine,
        "resonator_engine",
        "Resonator",
        RESONATOR,
        ResonatorEngine::ALL.len(),
        |index| ResonatorEngine::ALL[index].name(),
        "The engine that resonates; Dry passes the exciter through.",
    ),
    amount(
        ParamId::ResonatorStructure,
        "resonator_structure",
        "Structure",
        RESONATOR,
        "String: from flexible to stiff. Modal: from string through bar and drum skin to plate. Filter: takes the second resonance from the octave up over the harmonics. Comb: takes the second comb from unison over a slow beat, a minor third and a fifth to the octave. Tube: from a bore that widens over a straight one, with odd partials only, to one that narrows and is hollow; between those the partials are not harmonic. With all but the filter and the tube, the saw, FM, wavetable and additive exciters also scrape more, to reach partials that are not harmonic.",
    ),
    amount(
        ParamId::ResonatorBrightness,
        "resonator_brightness",
        "Brightness",
        RESONATOR,
        "How strongly and how long the high partials ring. Filter: how much of the second resonance is heard and for how long, and how gentle its slope is.",
    ),
    amount(
        ParamId::ResonatorDamping,
        "resonator_damping",
        "Damping",
        RESONATOR,
        "From a ring of 12 seconds to a muted one. Filter: also takes the second resonance from a whistle to a plain lowpass. Tube: with a long noise, from a steady blown tone to mere breath.",
    ),
    amount(
        ParamId::ResonatorLevel,
        "resonator_level",
        "Resonator Level",
        RESONATOR,
        "Level of the resonator in the output.",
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
        "How soon a released key ends the note: 0 lets the resonator ring on, 1 chokes it.",
    ),
    amount(
        ParamId::LfoRate,
        "lfo_rate",
        "LFO Rate",
        LFO,
        "Speed of the LFO, from 0.05 to 30 Hz by equal ratios; 0.7 is 4.4 Hz. Used when lfo_clock_sync is off.",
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
            ParamId::LfoRetrigger,
            "lfo_retrigger",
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
        "Plays the held keys one after another, each for a step of clock_divide at bpm.",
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
            "Tempo of the arpeggiator, a synced LFO and a synced delay. While the instrument follows MIDI clock, that sets the tempo.",
        )
    },
    choice(
        ParamId::ClockDivide,
        "clock_divide",
        "Division",
        CLOCK,
        ClockDivision::ALL.len(),
        |index| ClockDivision::from_index(index).name(),
        "Length of a clock step relative to the beat: a step of the arpeggiator, and what the length of a synced LFO counts in.",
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
];

/// Those after them, which came later.
const LAST_SPECS: [ParamSpec; ParamId::ALL.len() - ParamId::LfoClockSync as usize] = [
    toggle(
        ParamId::LfoClockSync,
        "lfo_clock_sync",
        "LFO Clock Sync",
        LFO,
        "On: a cycle of the LFO lasts lfo_sync_division, at the tempo of bpm or MIDI clock, in place of lfo_rate.",
    ),
    choice(
        ParamId::LfoSyncDivision,
        "lfo_sync_division",
        "LFO Length",
        LFO,
        LfoSyncDivision::ALL.len(),
        |index| LfoSyncDivision::from_index(index).name(),
        "Length of a cycle of the LFO in steps of clock_divide when lfo_clock_sync is on. With steps of an eighth, 8 Steps is a bar and 2 Steps a quarter note.",
    ),
    amount(
        ParamId::SawScrape,
        "saw_scrape",
        "Saw Scrape",
        EXCITER,
        "Saw exciter only. Noise of the bow on the wave: 0 is what the resonator asks for (none for most), 1 the most. The scrape reaches partials of a stiff or metallic resonator that a harmonic wave passes by.",
    ),
    amount(
        ParamId::SawWidth,
        "saw_width",
        "Saw Width",
        EXCITER,
        "Saw exciter only. 0 is the plain wave; up to 0.25 it turns into a square (hollow, odd partials), and from there the pulse narrows to a nasal one. A triangle (exciter_shape) becomes a trapezoid.",
    ),
    amount(
        ParamId::NoiseDensity,
        "noise_density",
        "Noise Density",
        EXCITER,
        "Noise exciter only. 1 is as dense as exciter_shape asks for; lower thins the grains out, to single drops and crackle at 0. A strike always has one grain, so no pluck is silent.",
    ),
    bipolar(
        ParamId::MalletWeight,
        "mallet_weight",
        "Mallet Weight",
        EXCITER,
        "Mallet exciter only. Above 0 a heavier mallet: a longer, duller and stronger blow, with slower bounces and a slower roll. Below 0 a light one: short, bright and quick.",
    ),
    bipolar(
        ParamId::FmFine,
        "fm_fine",
        "FM Fine",
        EXCITER,
        "FM exciter only. Detunes the modulator by the cube of this in semitones, up to one either way: 0.35 is 4 cents, a slow beat; 1 is clangorous.",
    ),
    amount(
        ParamId::FmFeedback,
        "fm_feedback",
        "FM Feedback",
        EXCITER,
        "FM exciter only. How far the modulator modulates itself: from a sine towards a saw, which fills the spectrum up. Heard as far as exciter_colour, the index, is up; high notes get less.",
    ),
    choice(
        ParamId::WavetableBank,
        "wavetable_bank",
        "Wavetable Bank",
        EXCITER,
        WavetableBank::ALL.len(),
        |index| WavetableBank::ALL[index].name(),
        "Wavetable exciter only. The row of waves that exciter_shape goes through. Mixed: glass, vowels, pulse, organ, sine, square, saw. Sweep: a resonance that climbs over the harmonics, as a filter sweep. Sparse: wide gaps between the partials, from powers of four to every third one; hollow and metallic but in tune.",
    ),
    amount(
        ParamId::WavetableDetune,
        "wavetable_detune",
        "Wavetable Detune",
        EXCITER,
        "Wavetable exciter only. A second copy of the wave, 30 cents times the square of this apart, one as far below the note as the other is above. 0 is one copy, 0.4 a gentle chorus, 1 a wide beat, which a resonator with a long ring answers less.",
    ),
    amount(
        ParamId::AdditivePartials,
        "additive_partials",
        "Additive Partials",
        EXCITER,
        "Additive exciter only. How many partials there are: from the first alone at 0 to all 28 at 1, more slowly at the low end.",
    ),
    bipolar(
        ParamId::AdditiveOddEven,
        "additive_odd_even",
        "Additive Odd/Even",
        EXCITER,
        "Additive exciter only. Balance of the partials: -1 leaves the odd ones (hollow, as a clarinet), 0 all, 1 the even ones beside the first (an octave brighter).",
    ),
    bipolar(
        ParamId::StringStrike,
        "string_strike",
        "String Strike",
        RESONATOR,
        "String resonator only. Where the string is struck or bowed: 0 is the place that goes with exciter_colour, 1 the very end (thin, bright), -1 the middle (hollow, no even partials).",
    ),
    amount(
        ParamId::StringPickup,
        "string_pickup",
        "String Pickup",
        RESONATOR,
        "String resonator only. Where the string is heard: 0 is the bridge, with every partial. Up to 0.25 a pickup near the end takes its place, thin and nasal; from there it moves to the middle, round and hollow, at 1.",
    ),
    bipolar(
        ParamId::ModalStrike,
        "modal_strike",
        "Modal Strike",
        RESONATOR,
        "Modal resonator only. Where the object is struck, as string_strike.",
    ),
    amount(
        ParamId::ModalPickup,
        "modal_pickup",
        "Modal Pickup",
        RESONATOR,
        "Modal resonator only. Where the object is heard, as string_pickup. A change is for what comes in from then on: modes that ring keep their levels.",
    ),
    choice(
        ParamId::FilterMode,
        "filter_mode",
        "Filter Mode",
        RESONATOR,
        FilterMode::ALL.len(),
        |index| FilterMode::ALL[index].name(),
        "Filter resonator only. What passes beside the resonances: Low what is below them, Band what is around them, High what is above.",
    ),
    amount(
        ParamId::FilterDrive,
        "filter_drive",
        "Filter Drive",
        RESONATOR,
        "Filter resonator only. Saturation of what comes out of the filters: warm at 0.3, distorted and louder in the tail at 1. The tuning stays; high notes get less.",
    ),
    choice(
        ParamId::CombPolarity,
        "comb_polarity",
        "Comb Polarity",
        RESONATOR,
        CombPolarity::ALL.len(),
        |index| CombPolarity::ALL[index].name(),
        "Comb resonator only. Positive: every partial. Negative: odd partials only, at the same pitch; hollow.",
    ),
    bipolar(
        ParamId::CombTuning,
        "comb_tuning",
        "Comb Tuning",
        RESONATOR,
        "Comb resonator only. Moves the second comb from the interval of resonator_structure by 12 semitones times the cube of this: 0.44 is a semitone up, 0.84 a fifth, 1 an octave.",
    ),
    bipolar(
        ParamId::TubeBreath,
        "tube_breath",
        "Tube Breath",
        RESONATOR,
        "Tube resonator only. Air that is heard beside the tone: -1 hardly any, 0 the usual, 1 a lot. With the noise exciter it is that of a long noise (exciter_contour above 0.5); with a wave it is a hiss on it. The mallet has none.",
    ),
    bipolar(
        ParamId::TubeReed,
        "tube_reed",
        "Tube Reed",
        RESONATOR,
        "Tube resonator only. Stiffness of the reed: -1 soft, speaks with little breath, reedy and loud; 1 stiff, needs more breath and is pure, almost a sine. Heard with a long noise (exciter_contour above 0.5), which is what blows the reed.",
    ),
    amount(
        ParamId::Lfo2Rate,
        "lfo2_rate",
        "LFO 2 Rate",
        LFO2,
        "Speed of the second LFO, from 0.05 to 30 Hz by equal ratios. Used when lfo2_clock_sync is off.",
    ),
    choice(
        ParamId::Lfo2Wave,
        "lfo2_wave",
        "LFO 2 Wave",
        LFO2,
        5,
        |index| lfo_wave_name(LfoWaveform::from_index(index)),
        "Shape of the second LFO. Triangle and Random swing both ways, the others from 0 up.",
    ),
    ParamSpec {
        kind: ParamKind::Toggle,
        ..amount(
            ParamId::Lfo2Retrigger,
            "lfo2_retrigger",
            "LFO 2 Retrigger",
            LFO2,
            "On: every strike starts the second LFO anew. Off: it runs on from note to note.",
        )
    },
    toggle(
        ParamId::Lfo2ClockSync,
        "lfo2_clock_sync",
        "LFO 2 Clock Sync",
        LFO2,
        "On: lfo2_sync_division at the tempo takes the place of lfo2_rate.",
    ),
    choice(
        ParamId::Lfo2SyncDivision,
        "lfo2_sync_division",
        "LFO 2 Division",
        LFO2,
        LfoSyncDivision::ALL.len(),
        |index| LfoSyncDivision::from_index(index).name(),
        "Length of a cycle of the second LFO in steps of clock_divide, when it is synced.",
    ),
    amount(
        ParamId::Envelope2Attack,
        "env2_attack",
        "Env 2 Attack",
        ENVELOPE2,
        "Attack of the second modulation envelope, from 1 ms to 10 s by equal ratios.",
    ),
    amount(
        ParamId::Envelope2Decay,
        "env2_decay",
        "Env 2 Decay",
        ENVELOPE2,
        "Decay of the second envelope to its sustain, from 1 ms to 10 s.",
    ),
    amount(
        ParamId::Envelope2Sustain,
        "env2_sustain",
        "Env 2 Sustain",
        ENVELOPE2,
        "Where the second envelope stays while the key is held.",
    ),
    amount(
        ParamId::Envelope2Release,
        "env2_release",
        "Env 2 Release",
        ENVELOPE2,
        "Release of the second envelope after the key, from 1 ms to 10 s.",
    ),
    toggle(
        ParamId::LfoEnabled,
        "lfo_enabled",
        "LFO On",
        LFO,
        "Off: the LFO moves nothing; the routes from it keep their settings.",
    ),
    toggle(
        ParamId::Lfo2Enabled,
        "lfo2_enabled",
        "LFO 2 On",
        LFO2,
        "Off: the second LFO moves nothing; the routes from it keep their settings.",
    ),
    toggle(
        ParamId::Mod1Enabled,
        "mod1_enabled",
        "Mod 1 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod2Enabled,
        "mod2_enabled",
        "Mod 2 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod3Enabled,
        "mod3_enabled",
        "Mod 3 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod4Enabled,
        "mod4_enabled",
        "Mod 4 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod5Enabled,
        "mod5_enabled",
        "Mod 5 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod6Enabled,
        "mod6_enabled",
        "Mod 6 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod7Enabled,
        "mod7_enabled",
        "Mod 7 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    toggle(
        ParamId::Mod8Enabled,
        "mod8_enabled",
        "Mod 8 On",
        MODULATION,
        "Off: the route keeps its settings and changes nothing.",
    ),
    choice(
        ParamId::PlayMode,
        "play_mode",
        "Play Mode",
        PLAY,
        PlayMode::ALL.len(),
        |index| PlayMode::ALL[index].name(),
        "Mono: one note at a time, with legato and glide. Poly: a note for each key. The Daisy has one voice and is always Mono.",
    ),
    choice(
        ParamId::UnisonVoices,
        "unison_voices",
        "Unison",
        PLAY,
        UNISON_VOICES.len(),
        |index| UNISON_VOICES[index],
        "Voices for each note, detuned against each other. In Poly it divides the number of notes: 16 voices play 8 notes of 2, or 4 of 4.",
    ),
    amount(
        ParamId::UnisonDetune,
        "unison_detune",
        "Unison Detune",
        PLAY,
        "Detune of the outermost unison voices, from 0 to 50 cents; 0.2 is 10 cents.",
    ),
    amount(
        ParamId::VoiceSpread,
        "voice_spread",
        "Voice Spread",
        PLAY,
        "Places the voices between left and right: 0 all in the middle, 1 as wide as it goes.",
    ),
];

const UNISON_VOICES: [&str; 16] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

const SOURCE_DESCRIPTION: &str = "What moves the destination of this route; Off turns the route off. LFO, the modulation Envelope, the key's Velocity, the Mod Wheel (CC 1), Aftertouch, or the second LFO or envelope.";
const DESTINATION_DESCRIPTION: &str = "What this route moves: a macro of the exciter (Colour, Shape, Contour) or the resonator (Structure, Brightness, Damping), the Pitch or the Level.";
const AMOUNT_DESCRIPTION: &str = "How far, from -1 to 1. To a macro: the share of its range that a full source adds. To the pitch: 24 semitones times the cube, so 0.35 is about a semitone and 0.2 a gentle vibrato. To the level: a depth below Resonator Level; above 0 the source opens it from 1 minus the amount up to full, below 0 the source turns it down.";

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

/// `first`, the three parameters of each route of the matrix, and `last`.
const fn with_slots<const FIRST: usize, const LAST: usize>(
    first: [ParamSpec; FIRST],
    last: [ParamSpec; LAST],
) -> [ParamSpec; ParamId::ALL.len()] {
    assert!(FIRST + 3 * MOD_SLOTS + LAST == ParamId::ALL.len());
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
    let mut index = 0;
    while index < LAST {
        specs[FIRST + 3 * MOD_SLOTS + index] = last[index];
        index += 1;
    }
    specs
}

const EXCITER: &str = "exciter";
const RESONATOR: &str = "resonator";
const PLAY: &str = "play";
const LFO: &str = "lfo";
const ENVELOPE: &str = "envelope";
const LFO2: &str = "lfo_2";
const ENVELOPE2: &str = "envelope_2";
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

/// From -1 to 1, with 0 in the middle.
const fn bipolar(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        kind: ParamKind::Continuous(ParamUnit::Bipolar),
        min: -1.0,
        ..amount(id, key, label, group, description)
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
