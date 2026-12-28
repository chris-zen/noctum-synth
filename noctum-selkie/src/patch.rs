//! A sound: the engines and macros of the exciter and the resonator, what modulates
//! them, the arpeggiator and the effects.

#[cfg(feature = "serde")]
use alloc::vec::Vec;

#[cfg(feature = "serde")]
use crate::{
    multi::{Layer, MAX_TIMBRES, Multi},
    zone::Zone,
};
#[cfg(feature = "serde")]
use noctum_core::sequencer::PatternBank;
use noctum_core::{
    arp::ArpMode,
    dsp::lfo::LfoWaveform,
    tempo::{ClockDivision, DEFAULT_TEMPO_BPM, LfoSyncDivision},
};
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

#[cfg(feature = "serde")]
use crate::program::Program;
use crate::{
    macros::lfo_rate_hz,
    models::{ExciterModels, ResonatorModels},
    param::ParamId,
};

/// Routes of the modulation matrix.
pub const MOD_SLOTS: usize = 8;

/// The version [`PatchFile`] writes of a sound without patterns.
#[cfg(feature = "serde")]
pub const PATCH_SCHEMA_VERSION: u8 = 1;

/// The version of a file with patterns. Earlier builds refuse it, where they would drop
/// the patterns.
#[cfg(feature = "serde")]
const PATTERNS_SCHEMA_VERSION: u8 = 2;
/// The version of a file with a zone or several timbres. Builds from before refuse it
/// rather than lose them.
#[cfg(feature = "serde")]
pub const TIMBRES_SCHEMA_VERSION: u8 = 3;

/// A sound as the engine plays it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Patch {
    pub exciter: ExciterPatch,
    pub resonator: ResonatorPatch,
    pub play: PlayPatch,
    pub lfo: LfoPatch,
    pub envelope: ModEnvelopePatch,
    /// A second LFO and envelope, sources of the matrix as the first are.
    pub lfo2: LfoPatch,
    pub envelope2: ModEnvelopePatch,
    pub modulation: [ModSlot; MOD_SLOTS],
    pub arp: ArpPatch,
    pub clock: ClockPatch,
    pub delay: DelayPatch,
    pub reverb: ReverbPatch,
}

impl Default for Patch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Patch {
    /// The sound of a new patch.
    pub const DEFAULT: Self = Self {
        exciter: ExciterPatch::DEFAULT,
        resonator: ResonatorPatch::DEFAULT,
        play: PlayPatch::DEFAULT,
        lfo: LfoPatch::DEFAULT,
        envelope: ModEnvelopePatch::DEFAULT,
        lfo2: LfoPatch::DEFAULT,
        envelope2: ModEnvelopePatch::DEFAULT,
        modulation: [ModSlot::DEFAULT; MOD_SLOTS],
        arp: ArpPatch::DEFAULT,
        clock: ClockPatch::DEFAULT,
        delay: DelayPatch::DEFAULT,
        reverb: ReverbPatch::DEFAULT,
    };

    /// Whether a route of this patch changes anything: it is on, it has a
    /// source and an amount, and its LFO, if that is the source, is on.
    pub fn is_live(&self, route: &ModSlot) -> bool {
        route.is_active()
            && match route.source {
                ModSource::Lfo => self.lfo.enabled,
                ModSource::Lfo2 => self.lfo2.enabled,
                _ => true,
            }
    }

    /// Value of a parameter, in the unit of its [`ParamId::spec`].
    pub fn param(&self, id: ParamId) -> f32 {
        let Self {
            exciter,
            resonator,
            play,
            lfo,
            envelope,
            lfo2,
            envelope2,
            modulation,
            arp,
            clock,
            delay,
            reverb,
        } = self;
        if let Some((slot, field)) = id.mod_slot() {
            let ModSlot {
                source,
                destination,
                amount,
                ..
            } = modulation[slot];
            return match field {
                0 => position(&ModSource::ALL, source),
                1 => position(&ModDestination::ALL, destination),
                _ => amount,
            };
        }
        if let Some(slot) = id.mod_enabled() {
            return f32::from(u8::from(modulation[slot].enabled));
        }
        match id {
            ParamId::ExciterEngine => position(&ExciterEngine::ALL, exciter.engine),
            ParamId::ExciterColour => exciter.colour,
            ParamId::ExciterShape => exciter.shape,
            ParamId::ExciterContour => exciter.contour,
            ParamId::ExciterLevel => exciter.level,
            ParamId::ResonatorEngine => position(&ResonatorEngine::ALL, resonator.engine),
            ParamId::ResonatorStructure => resonator.structure,
            ParamId::ResonatorBrightness => resonator.brightness,
            ParamId::ResonatorDamping => resonator.damping,
            ParamId::ResonatorLevel => resonator.level,
            ParamId::PlayGlide => play.glide,
            ParamId::PlayLegato => f32::from(u8::from(play.legato)),
            ParamId::PlayDamper => play.damper,
            ParamId::LfoEnabled => f32::from(u8::from(lfo.enabled)),
            ParamId::Lfo2Enabled => f32::from(u8::from(lfo2.enabled)),
            ParamId::PlayMode => position(&PlayMode::ALL, play.mode),
            ParamId::UnisonVoices => f32::from(play.unison_voices.saturating_sub(1)),
            ParamId::UnisonDetune => play.unison_detune,
            ParamId::VoiceSpread => play.voice_spread,
            ParamId::LfoRate => lfo.rate,
            ParamId::LfoWave => lfo.wave.index() as f32,
            ParamId::LfoRetrigger => f32::from(u8::from(lfo.key_sync)),
            ParamId::LfoClockSync => f32::from(u8::from(lfo.clock_sync)),
            ParamId::LfoSyncDivision => lfo.sync_division.index() as f32,
            ParamId::EnvelopeAttack => envelope.attack,
            ParamId::EnvelopeDecay => envelope.decay,
            ParamId::EnvelopeSustain => envelope.sustain,
            ParamId::EnvelopeRelease => envelope.release,
            ParamId::Lfo2Rate => lfo2.rate,
            ParamId::Lfo2Wave => lfo2.wave.index() as f32,
            ParamId::Lfo2Retrigger => f32::from(u8::from(lfo2.key_sync)),
            ParamId::Lfo2ClockSync => f32::from(u8::from(lfo2.clock_sync)),
            ParamId::Lfo2SyncDivision => lfo2.sync_division.index() as f32,
            ParamId::Envelope2Attack => envelope2.attack,
            ParamId::Envelope2Decay => envelope2.decay,
            ParamId::Envelope2Sustain => envelope2.sustain,
            ParamId::Envelope2Release => envelope2.release,
            ParamId::ArpEnabled => f32::from(u8::from(arp.enabled)),
            ParamId::ArpMode => arp.mode.index() as f32,
            ParamId::ArpRange => f32::from(arp.range.saturating_sub(1)),
            ParamId::ArpRepeats => f32::from(arp.repeats.saturating_sub(1)),
            ParamId::ArpRelatch => f32::from(u8::from(arp.relatch)),
            ParamId::ArpHold => f32::from(u8::from(arp.hold)),
            ParamId::Bpm => clock.bpm,
            ParamId::ClockDivide => clock.divide.index() as f32,
            ParamId::DelayMix => delay.mix,
            ParamId::DelayTime => delay.time,
            ParamId::DelaySync => position(&DelaySync::ALL, delay.sync),
            ParamId::DelayFeedback => delay.feedback,
            ParamId::DelayTone => delay.tone,
            ParamId::ReverbMix => reverb.mix,
            ParamId::ReverbDecay => reverb.decay,
            ParamId::ReverbTone => reverb.tone,
            // Those of the matrix are answered above.
            _ => (exciter.models.param(id))
                .or_else(|| resonator.models.param(id))
                .unwrap_or(0.0),
        }
    }

    /// Sets a parameter, brought into its range. NaN is ignored.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        if value.is_nan() {
            return;
        }
        let value = id.spec().clamp(value);
        let Self {
            exciter,
            resonator,
            play,
            lfo,
            envelope,
            lfo2,
            envelope2,
            modulation,
            arp,
            clock,
            delay,
            reverb,
        } = self;
        if let Some((slot, field)) = id.mod_slot() {
            let slot = &mut modulation[slot];
            match field {
                0 => slot.source = ModSource::ALL[value as usize],
                1 => slot.destination = ModDestination::ALL[value as usize],
                _ => slot.amount = value,
            }
            return;
        }
        if let Some(slot) = id.mod_enabled() {
            modulation[slot].enabled = value >= 0.5;
            return;
        }
        match id {
            ParamId::ExciterEngine => exciter.engine = ExciterEngine::ALL[value as usize],
            ParamId::ExciterColour => exciter.colour = value,
            ParamId::ExciterShape => exciter.shape = value,
            ParamId::ExciterContour => exciter.contour = value,
            ParamId::ExciterLevel => exciter.level = value,
            ParamId::ResonatorEngine => resonator.engine = ResonatorEngine::ALL[value as usize],
            ParamId::ResonatorStructure => resonator.structure = value,
            ParamId::ResonatorBrightness => resonator.brightness = value,
            ParamId::ResonatorDamping => resonator.damping = value,
            ParamId::ResonatorLevel => resonator.level = value,
            ParamId::PlayGlide => play.glide = value,
            ParamId::PlayLegato => play.legato = value >= 0.5,
            ParamId::PlayDamper => play.damper = value,
            ParamId::LfoEnabled => lfo.enabled = value >= 0.5,
            ParamId::Lfo2Enabled => lfo2.enabled = value >= 0.5,
            ParamId::PlayMode => play.mode = PlayMode::ALL[value as usize],
            ParamId::UnisonVoices => play.unison_voices = value as u8 + 1,
            ParamId::UnisonDetune => play.unison_detune = value,
            ParamId::VoiceSpread => play.voice_spread = value,
            ParamId::LfoRate => lfo.rate = value,
            ParamId::LfoWave => lfo.wave = LfoWaveform::from_index(value as usize),
            ParamId::LfoRetrigger => lfo.key_sync = value >= 0.5,
            ParamId::LfoClockSync => lfo.clock_sync = value >= 0.5,
            ParamId::LfoSyncDivision => {
                lfo.sync_division = LfoSyncDivision::from_index(value as usize);
            }
            ParamId::EnvelopeAttack => envelope.attack = value,
            ParamId::EnvelopeDecay => envelope.decay = value,
            ParamId::EnvelopeSustain => envelope.sustain = value,
            ParamId::EnvelopeRelease => envelope.release = value,
            ParamId::Lfo2Rate => lfo2.rate = value,
            ParamId::Lfo2Wave => lfo2.wave = LfoWaveform::from_index(value as usize),
            ParamId::Lfo2Retrigger => lfo2.key_sync = value >= 0.5,
            ParamId::Lfo2ClockSync => lfo2.clock_sync = value >= 0.5,
            ParamId::Lfo2SyncDivision => {
                lfo2.sync_division = LfoSyncDivision::from_index(value as usize);
            }
            ParamId::Envelope2Attack => envelope2.attack = value,
            ParamId::Envelope2Decay => envelope2.decay = value,
            ParamId::Envelope2Sustain => envelope2.sustain = value,
            ParamId::Envelope2Release => envelope2.release = value,
            ParamId::ArpEnabled => arp.enabled = value >= 0.5,
            ParamId::ArpMode => arp.mode = ArpMode::from_index(value as usize),
            ParamId::ArpRange => arp.range = value as u8 + 1,
            ParamId::ArpRepeats => arp.repeats = value as u8 + 1,
            ParamId::ArpRelatch => arp.relatch = value >= 0.5,
            ParamId::ArpHold => arp.hold = value >= 0.5,
            ParamId::Bpm => clock.bpm = value,
            ParamId::ClockDivide => clock.divide = ClockDivision::from_index(value as usize),
            ParamId::DelayMix => delay.mix = value,
            ParamId::DelayTime => delay.time = value,
            ParamId::DelaySync => delay.sync = DelaySync::ALL[value as usize],
            ParamId::DelayFeedback => delay.feedback = value,
            ParamId::DelayTone => delay.tone = value,
            ParamId::ReverbMix => reverb.mix = value,
            ParamId::ReverbDecay => reverb.decay = value,
            ParamId::ReverbTone => reverb.tone = value,
            _ => {
                let is_set =
                    exciter.models.set_param(id, value) || resonator.models.set_param(id, value);
                debug_assert!(is_set, "{id:?}");
            }
        }
    }

    /// The patch with every value in range; the default takes the place of a
    /// NaN.
    pub fn validated(&self) -> Self {
        let mut valid = Self::default();
        for id in ParamId::ALL {
            valid.set_param(id, self.param(id));
        }
        valid
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExciterPatch {
    pub engine: ExciterEngine,
    pub colour: f32,
    pub shape: f32,
    pub contour: f32,
    pub level: f32,
    pub models: ExciterModels,
}

impl ExciterPatch {
    pub const DEFAULT: Self = Self {
        engine: ExciterEngine::Noise,
        colour: 0.7,
        shape: 1.0,
        contour: 0.1,
        level: 1.0,
        models: ExciterModels::DEFAULT,
    };
}

impl Default for ExciterPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResonatorPatch {
    pub engine: ResonatorEngine,
    pub structure: f32,
    pub brightness: f32,
    pub damping: f32,
    pub level: f32,
    pub models: ResonatorModels,
}

impl ResonatorPatch {
    pub const DEFAULT: Self = Self {
        engine: ResonatorEngine::String,
        structure: 0.0,
        brightness: 0.6,
        damping: 0.35,
        level: 1.0,
        models: ResonatorModels::DEFAULT,
    };
}

impl Default for ResonatorPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How the keys play the sound.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayPatch {
    pub glide: f32,
    pub legato: bool,
    pub damper: f32,
    /// Ignored by a build of one voice, which is mono.
    pub mode: PlayMode,
    /// Voices for a note, from 1.
    pub unison_voices: u8,
    /// See [`unison_width_cents`](crate::unison_width_cents).
    pub unison_detune: f32,
    /// How far the voices are spread between left and right.
    pub voice_spread: f32,
}

impl PlayPatch {
    /// As the instrument played before it had these: a released note ends in
    /// 0.4 seconds.
    pub const DEFAULT: Self = Self {
        glide: 0.0,
        legato: false,
        damper: 0.62,
        mode: PlayMode::Mono,
        unison_voices: 1,
        unison_detune: 0.2,
        voice_spread: 0.0,
    };
}

impl Default for PlayPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How many notes sound at a time.
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    /// One: a new key takes over from the last.
    #[default]
    Mono,
    /// A voice, or a unison stack, for each key.
    Poly,
}

impl PlayMode {
    /// A new value goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 2] = [Self::Mono, Self::Poly];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Mono => "Mono",
            Self::Poly => "Poly",
        }
    }
}

/// The low-frequency oscillator.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LfoPatch {
    /// Off, it moves nothing: the routes from it count as off.
    pub enabled: bool,
    /// From 0.05 to 30 Hz by equal ratios: see [`lfo_rate_hz`](crate::lfo_rate_hz).
    pub rate: f32,
    pub wave: LfoWaveform,
    /// Whether every strike starts it anew.
    pub key_sync: bool,
    /// Whether [`Self::sync_division`] at the tempo takes the place of `rate`.
    pub clock_sync: bool,
    /// Length of a cycle in steps of [`ClockPatch::divide`].
    pub sync_division: LfoSyncDivision,
}

impl LfoPatch {
    pub const DEFAULT: Self = Self {
        enabled: true,
        rate: 0.7,
        wave: LfoWaveform::Triangle,
        key_sync: true,
        clock_sync: false,
        sync_division: LfoSyncDivision::Step1,
    };

    /// Cycles per second at a tempo, which [`ClockPatch`] divides into steps.
    pub fn hertz(&self, tempo_bpm: f32, divide: ClockDivision) -> f32 {
        if self.clock_sync {
            self.sync_division.rate_hz(tempo_bpm, divide)
        } else {
            lfo_rate_hz(self.rate)
        }
    }
}

impl Default for LfoPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The modulation envelope. Its times go from 1 ms to 10 s by equal ratios: see
/// [`envelope_seconds`](crate::envelope_seconds).
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModEnvelopePatch {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl ModEnvelopePatch {
    pub const DEFAULT: Self = Self {
        attack: 0.0,
        decay: 0.6,
        sustain: 0.0,
        release: 0.5,
    };
}

impl Default for ModEnvelopePatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// One route of the modulation matrix.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModSlot {
    /// Off, the route keeps what it is set to and changes nothing.
    pub enabled: bool,
    pub source: ModSource,
    pub destination: ModDestination,
    /// From -1 to 1. To a macro, the share of its range that a full source
    /// adds; to the pitch, see
    /// [`pitch_mod_semitones`](crate::pitch_mod_semitones). To the level it is
    /// a depth below the Resonator Level: above 0 the source opens the level from
    /// `1 - amount` to all of it, below 0 the source takes it down.
    pub amount: f32,
}

impl ModSlot {
    pub const DEFAULT: Self = Self {
        enabled: true,
        source: ModSource::Off,
        destination: ModDestination::ExciterColour,
        amount: 0.0,
    };
}

impl Default for ModSlot {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl ModSlot {
    /// Whether it changes anything.
    pub(crate) fn is_active(&self) -> bool {
        self.enabled && self.source != ModSource::Off && self.amount != 0.0
    }
}

/// What moves a destination.
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModSource {
    /// The slot does nothing.
    Off,
    /// Triangle and random swing both ways, the other waves from 0 up.
    Lfo,
    /// The modulation envelope, from 0 to 1.
    Envelope,
    /// That of the key, from 0 to 1.
    Velocity,
    /// Controller 1, from 0 to 1.
    ModWheel,
    /// Channel or polyphonic key pressure, from 0 to 1.
    Aftertouch,
    /// The second LFO, as [`Self::Lfo`].
    #[cfg_attr(feature = "serde", serde(rename = "lfo_2"))]
    Lfo2,
    /// The second envelope, as [`Self::Envelope`].
    #[cfg_attr(feature = "serde", serde(rename = "envelope_2"))]
    Envelope2,
}

impl ModSource {
    /// A new source goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 8] = [
        Self::Off,
        Self::Lfo,
        Self::Envelope,
        Self::Velocity,
        Self::ModWheel,
        Self::Aftertouch,
        Self::Lfo2,
        Self::Envelope2,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Lfo => "LFO",
            Self::Envelope => "Envelope",
            Self::Velocity => "Velocity",
            Self::ModWheel => "Mod Wheel",
            Self::Aftertouch => "Aftertouch",
            Self::Lfo2 => "LFO 2",
            Self::Envelope2 => "Envelope 2",
        }
    }
}

/// What a source moves.
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModDestination {
    ExciterColour,
    ExciterShape,
    ExciterContour,
    #[cfg_attr(feature = "serde", serde(alias = "body_structure"))]
    ResonatorStructure,
    #[cfg_attr(feature = "serde", serde(alias = "body_brightness"))]
    ResonatorBrightness,
    #[cfg_attr(feature = "serde", serde(alias = "body_damping"))]
    ResonatorDamping,
    Pitch,
    Level,
}

impl ModDestination {
    /// A new destination goes at the end: a parameter value is a place in this
    /// list.
    pub const ALL: [Self; 8] = [
        Self::ExciterColour,
        Self::ExciterShape,
        Self::ExciterContour,
        Self::ResonatorStructure,
        Self::ResonatorBrightness,
        Self::ResonatorDamping,
        Self::Pitch,
        Self::Level,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::ExciterColour => "Colour",
            Self::ExciterShape => "Shape",
            Self::ExciterContour => "Contour",
            Self::ResonatorStructure => "Structure",
            Self::ResonatorBrightness => "Brightness",
            Self::ResonatorDamping => "Damping",
            Self::Pitch => "Pitch",
            Self::Level => "Level",
        }
    }
}

/// The arpeggiator, which plays the held keys one after another. With
/// [`Patch::clock`] it says when.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArpPatch {
    pub enabled: bool,
    pub mode: ArpMode,
    /// Octaves it spans, 1 to 3.
    pub range: u8,
    /// Times each note plays, 1 to 3.
    pub repeats: u8,
    /// Whether a new chord replaces the notes that hold or the pedal keeps
    /// instead of joining them.
    pub relatch: bool,
    /// Whether it plays on after the keys are up.
    pub hold: bool,
}

impl ArpPatch {
    pub const DEFAULT: Self = Self {
        enabled: false,
        mode: ArpMode::Up,
        range: 1,
        repeats: 1,
        relatch: false,
        hold: false,
    };
}

impl Default for ArpPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The tempo of the arpeggiator, and of an LFO and a delay that follow it.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockPatch {
    /// From 30 to 250. MIDI clock takes its place while the instrument follows
    /// one.
    pub bpm: f32,
    /// The length of a step of the arpeggiator, in which a synced LFO counts.
    pub divide: ClockDivision,
}

impl ClockPatch {
    pub const DEFAULT: Self = Self {
        bpm: DEFAULT_TEMPO_BPM,
        divide: ClockDivision::Eighth,
    };
}

impl Default for ClockPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The delay: mono, with darkening repeats.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayPatch {
    /// Level of the echoes beside the dry sound; 0 is off.
    pub mix: f32,
    /// From 20 ms to 2 s by equal ratios: see
    /// [`delay_time_seconds`](crate::delay_time_seconds).
    pub time: f32,
    /// A note value takes the place of `time`.
    pub sync: DelaySync,
    /// See [`delay_feedback`](crate::delay_feedback).
    pub feedback: f32,
    /// See [`delay_tone_hz`](crate::delay_tone_hz).
    pub tone: f32,
}

impl DelayPatch {
    pub const DEFAULT: Self = Self {
        mix: 0.0,
        time: 0.6,
        sync: DelaySync::Off,
        feedback: 0.4,
        tone: 0.6,
    };
}

impl Default for DelayPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The note value an echo takes at the tempo, as the Rev2's synced delays
/// have them.
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelaySync {
    /// The time is in seconds.
    Off,
    Whole,
    HalfDotted,
    Half,
    QuarterDotted,
    Quarter,
    HalfTriplet,
    EighthDotted,
    Eighth,
    EighthTriplet,
    SixteenthDotted,
    Sixteenth,
}

impl DelaySync {
    /// A new value goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 12] = [
        Self::Off,
        Self::Whole,
        Self::HalfDotted,
        Self::Half,
        Self::QuarterDotted,
        Self::Quarter,
        Self::HalfTriplet,
        Self::EighthDotted,
        Self::Eighth,
        Self::EighthTriplet,
        Self::SixteenthDotted,
        Self::Sixteenth,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Whole => "1/1",
            Self::HalfDotted => "1/2 Dot",
            Self::Half => "1/2",
            Self::QuarterDotted => "1/4 Dot",
            Self::Quarter => "1/4",
            Self::HalfTriplet => "1/2 Trip",
            Self::EighthDotted => "1/8 Dot",
            Self::Eighth => "1/8",
            Self::EighthTriplet => "1/8 Trip",
            Self::SixteenthDotted => "1/16 Dot",
            Self::Sixteenth => "1/16",
        }
    }

    /// Its length in quarter notes, or `None` for [`Self::Off`].
    pub const fn beats(self) -> Option<f32> {
        Some(match self {
            Self::Off => return None,
            Self::Whole => 4.0,
            Self::HalfDotted => 3.0,
            Self::Half => 2.0,
            Self::QuarterDotted => 1.5,
            Self::Quarter => 1.0,
            Self::HalfTriplet => 4.0 / 3.0,
            Self::EighthDotted => 0.75,
            Self::Eighth => 0.5,
            Self::EighthTriplet => 1.0 / 3.0,
            Self::SixteenthDotted => 0.375,
            Self::Sixteenth => 0.25,
        })
    }
}

/// The reverb, after the delay.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbPatch {
    /// Level of the reverberation beside what goes into it; 0 is off.
    pub mix: f32,
    /// See [`reverb_decay_seconds`](crate::reverb_decay_seconds).
    pub decay: f32,
    /// See [`reverb_tone_hz`](crate::reverb_tone_hz).
    pub tone: f32,
}

impl ReverbPatch {
    pub const DEFAULT: Self = Self {
        mix: 0.0,
        decay: 0.5,
        tone: 0.56,
    };
}

impl Default for ReverbPatch {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The name of an LFO wave, for hosts.
pub const fn lfo_wave_name(wave: LfoWaveform) -> &'static str {
    match wave {
        LfoWaveform::Triangle => "Triangle",
        LfoWaveform::Saw => "Saw",
        LfoWaveform::ReverseSaw => "Reverse Saw",
        LfoWaveform::Square => "Square",
        LfoWaveform::SampleAndHold => "Random",
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExciterEngine {
    Saw,
    Noise,
    /// A mallet on a Hertzian contact, which may bounce and roll.
    Mallet,
    /// Two sine operators, after Chowning.
    Fm,
    /// Our own wavetables, one morphing into the next.
    Wavetable,
    /// A sine for each partial, which may stretch apart.
    Additive,
}

impl ExciterEngine {
    /// A new engine goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 6] = [
        Self::Saw,
        Self::Noise,
        Self::Mallet,
        Self::Fm,
        Self::Wavetable,
        Self::Additive,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Saw => "Saw",
            Self::Noise => "Noise",
            Self::Mallet => "Mallet",
            Self::Fm => "FM",
            Self::Wavetable => "Wavetable",
            Self::Additive => "Additive",
        }
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResonatorEngine {
    /// No resonator: the exciter alone.
    Dry,
    String,
    Modal,
    /// Two OTA low-pass filters that ring: one at the note, one above it.
    Filter,
    Comb,
    /// A blown bore of two cylinders.
    Tube,
}

impl ResonatorEngine {
    /// A new engine goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 6] = [
        Self::Dry,
        Self::String,
        Self::Modal,
        Self::Filter,
        Self::Comb,
        Self::Tube,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Dry => "Dry",
            Self::String => "String",
            Self::Modal => "Modal",
            Self::Filter => "Filter",
            Self::Comb => "Comb",
            Self::Tube => "Tube",
        }
    }
}

/// A patch as a file holds it. A field that is missing, as in a file from
/// before the field existed, gets its default.
#[cfg(feature = "serde")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchFile {
    schema_version: u8,
    #[serde(default)]
    exciter: ExciterPatch,
    // `body` in files from before it had this name.
    #[serde(default, alias = "body")]
    resonator: ResonatorPatch,
    #[serde(default)]
    play: PlayPatch,
    #[serde(default)]
    lfo: LfoPatch,
    #[serde(default)]
    envelope: ModEnvelopePatch,
    #[serde(default)]
    lfo2: LfoPatch,
    #[serde(default)]
    envelope2: ModEnvelopePatch,
    #[serde(default, deserialize_with = "slots")]
    modulation: [ModSlot; MOD_SLOTS],
    #[serde(default)]
    arp: ArpPatch,
    #[serde(default)]
    clock: ClockPatch,
    #[serde(default)]
    delay: DelayPatch,
    #[serde(default)]
    reverb: ReverbPatch,
    #[serde(default, skip_serializing_if = "PatternBank::is_empty")]
    patterns: PatternBank,
    /// Where the sound is played, if not everywhere in the middle at full level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zone: Option<Zone>,
    /// The timbres after this one, each with its zone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    timbres: Vec<PatchFile>,
}

/// Reads up to [`MOD_SLOTS`] routes: those that a file lacks stay off.
#[cfg(feature = "serde")]
fn slots<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[ModSlot; MOD_SLOTS], D::Error> {
    struct Slots;

    impl<'de> serde::de::Visitor<'de> for Slots {
        type Value = [ModSlot; MOD_SLOTS];

        fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            write!(formatter, "at most {MOD_SLOTS} modulation routes")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut slots = Self::Value::default();
            let mut count = 0;
            while let Some(slot) = sequence.next_element()? {
                *slots
                    .get_mut(count)
                    .ok_or_else(|| serde::de::Error::invalid_length(count + 1, &self))? = slot;
                count += 1;
            }
            Ok(slots)
        }
    }

    deserializer.deserialize_seq(Slots)
}

#[cfg(feature = "serde")]
impl From<&Patch> for PatchFile {
    fn from(patch: &Patch) -> Self {
        Self {
            schema_version: PATCH_SCHEMA_VERSION,
            exciter: patch.exciter,
            resonator: patch.resonator,
            play: patch.play,
            lfo: patch.lfo,
            envelope: patch.envelope,
            lfo2: patch.lfo2,
            envelope2: patch.envelope2,
            modulation: patch.modulation,
            arp: patch.arp,
            clock: patch.clock,
            delay: patch.delay,
            reverb: patch.reverb,
            patterns: PatternBank::default(),
            zone: None,
            timbres: Vec::new(),
        }
    }
}

#[cfg(feature = "serde")]
impl From<&Program> for PatchFile {
    fn from(program: &Program) -> Self {
        let mut file = Self::from(&program.patch);
        if !program.patterns.is_empty() {
            file.schema_version = PATTERNS_SCHEMA_VERSION;
            file.patterns.clone_from(&program.patterns);
        }
        file
    }
}

#[cfg(feature = "serde")]
impl From<&Multi> for PatchFile {
    fn from(multi: &Multi) -> Self {
        let file = |layer: &Layer| {
            let mut file = Self::from(&layer.program);
            file.zone = (layer.zone != Zone::DEFAULT).then_some(layer.zone);
            file
        };
        let mut first = file(multi.layer(0));
        first.timbres = multi.layers()[1..].iter().map(file).collect();
        if first.zone.is_some() || !first.timbres.is_empty() {
            first.schema_version = TIMBRES_SCHEMA_VERSION;
        }
        first
    }
}

#[cfg(feature = "serde")]
impl PatchFile {
    /// All its timbres with their zones, or `None` for a version this build does not
    /// know or more timbres than it has.
    pub fn into_multi(mut self) -> Option<Multi> {
        let timbres = core::mem::take(&mut self.timbres);
        if timbres.len() >= MAX_TIMBRES {
            return None;
        }
        let layer = |file: Self| {
            if !file.timbres.is_empty() {
                return None;
            }
            let zone = file.zone.unwrap_or_default().validated();
            let program = file.into_program()?;
            Some(Layer { program, zone })
        };
        let layers = core::iter::once(self)
            .chain(timbres)
            .map(layer)
            .collect::<Option<Vec<_>>>()?;
        Some(Multi::from_layers(layers))
    }
}

#[cfg(feature = "serde")]
impl PatchFile {
    /// The patch without its patterns, see [`Self::into_program`].
    pub fn into_patch(self) -> Option<Patch> {
        self.into_program().map(|program| program.patch)
    }

    /// The patch and its patterns, with their values in range, or `None` for a version
    /// this build does not know.
    pub fn into_program(self) -> Option<Program> {
        let Self {
            schema_version,
            exciter,
            resonator,
            play,
            lfo,
            envelope,
            lfo2,
            envelope2,
            modulation,
            arp,
            clock,
            delay,
            reverb,
            mut patterns,
            zone: _,
            timbres: _,
        } = self;
        if !matches!(
            schema_version,
            PATCH_SCHEMA_VERSION | PATTERNS_SCHEMA_VERSION | TIMBRES_SCHEMA_VERSION
        ) {
            return None;
        }
        patterns.validate();
        Some(Program {
            patch: Patch {
                exciter,
                resonator,
                play,
                lfo,
                envelope,
                lfo2,
                envelope2,
                modulation,
                arp,
                clock,
                delay,
                reverb,
            }
            .validated(),
            patterns,
        })
    }
}

/// The place of `value` in the list of its choices.
pub(crate) fn position<T: PartialEq>(all: &[T], value: T) -> f32 {
    all.iter()
        .position(|candidate| *candidate == value)
        .unwrap_or(0) as f32
}

#[cfg(test)]
mod tests {
    extern crate std;

    #[cfg(feature = "serde")]
    use noctum_core::sequencer::{PatternEdit, RowSettings};

    use super::*;

    #[test]
    fn a_set_parameter_reads_back_and_leaves_the_others() {
        for id in ParamId::ALL {
            let default = Patch::default();
            let mut patch = default;
            let spec = id.spec();
            let value = if default.param(id) == spec.min {
                spec.max
            } else {
                spec.min
            };
            patch.set_param(id, value);
            for other in ParamId::ALL {
                let expected = if other == id {
                    value
                } else {
                    default.param(other)
                };
                assert_eq!(patch.param(other), expected, "{id:?} {other:?}");
            }
        }
    }

    #[test]
    fn values_are_brought_into_range_and_nan_is_ignored() {
        let mut patch = Patch::default();
        patch.set_param(ParamId::ResonatorEngine, f32::INFINITY);
        assert_eq!(
            patch.resonator.engine,
            *ResonatorEngine::ALL.last().unwrap()
        );
        patch.set_param(ParamId::ResonatorDamping, -3.0);
        assert_eq!(patch.resonator.damping, 0.0);
        patch.set_param(ParamId::ResonatorDamping, f32::NAN);
        assert_eq!(patch.resonator.damping, 0.0);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_round_trips() {
        let mut patch = Patch::default();
        for (index, id) in ParamId::ALL.into_iter().enumerate() {
            patch.set_param(id, index as f32 * 0.08 % 1.0);
        }
        let json = serde_json::to_string(&PatchFile::from(&patch)).unwrap();
        let file: PatchFile = serde_json::from_str(&json).unwrap();
        assert_eq!(file.into_patch(), Some(patch));
    }

    /// Files and controllers hold an engine by its place or its name, so neither
    /// of those of an engine there is may change.
    #[test]
    fn an_engine_keeps_its_place() {
        let mut patch = Patch::default();
        let names: [_; ExciterEngine::ALL.len()] =
            ["Saw", "Noise", "Mallet", "FM", "Wavetable", "Additive"];
        for (value, engine) in names.into_iter().enumerate() {
            patch.set_param(ParamId::ExciterEngine, value as f32);
            assert_eq!(patch.exciter.engine.name(), engine);
        }
        let names: [_; ResonatorEngine::ALL.len()] =
            ["Dry", "String", "Modal", "Filter", "Comb", "Tube"];
        for (value, engine) in names.into_iter().enumerate() {
            patch.set_param(ParamId::ResonatorEngine, value as f32);
            assert_eq!(patch.resonator.engine.name(), engine);
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn every_engine_has_its_name_in_a_file() {
        // Of the same length, so that a new engine cannot be left out.
        let names: [_; ExciterEngine::ALL.len()] =
            ["saw", "noise", "mallet", "fm", "wavetable", "additive"];
        for (engine, name) in ExciterEngine::ALL.into_iter().zip(names) {
            let json = serde_json::to_string(&engine).unwrap();
            assert_eq!(json, serde_json::to_string(name).unwrap());
        }
        let names: [_; ResonatorEngine::ALL.len()] =
            ["dry", "string", "modal", "filter", "comb", "tube"];
        for (engine, name) in ResonatorEngine::ALL.into_iter().zip(names) {
            let json = serde_json::to_string(&engine).unwrap();
            assert_eq!(json, serde_json::to_string(name).unwrap());
        }
    }

    /// Routes, their sources and their destinations are held by name.
    #[cfg(feature = "serde")]
    #[test]
    fn a_route_has_its_names_in_a_file() {
        let sources = [
            "off",
            "lfo",
            "envelope",
            "velocity",
            "mod_wheel",
            "aftertouch",
        ];
        for (source, name) in ModSource::ALL.into_iter().zip(sources) {
            let json = serde_json::to_string(&source).unwrap();
            assert_eq!(json, serde_json::to_string(name).unwrap());
        }
        let destinations: [_; ModDestination::ALL.len()] = [
            "exciter_colour",
            "exciter_shape",
            "exciter_contour",
            "resonator_structure",
            "resonator_brightness",
            "resonator_damping",
            "pitch",
            "level",
        ];
        for (destination, name) in ModDestination::ALL.into_iter().zip(destinations) {
            let json = serde_json::to_string(&destination).unwrap();
            assert_eq!(json, serde_json::to_string(name).unwrap());
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_may_hold_fewer_routes_but_not_more() {
        let read = |routes: usize| {
            let route = r#"{"source": "lfo", "destination": "pitch", "amount": 0.5}"#;
            let routes = std::vec![route; routes].join(",");
            let json = std::format!(r#"{{"schema_version": 1, "modulation": [{routes}]}}"#);
            serde_json::from_str::<PatchFile>(&json).map(|file| file.into_patch().unwrap())
        };
        let patch = read(2).unwrap();
        assert_eq!(patch.modulation[1].source, ModSource::Lfo);
        assert_eq!(patch.modulation[1].destination, ModDestination::Pitch);
        assert_eq!(patch.modulation[2], ModSlot::default());
        assert!(read(MOD_SLOTS).is_ok());
        assert!(read(MOD_SLOTS + 1).is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_may_miss_fields_but_not_come_from_the_future() {
        let read = |json| {
            serde_json::from_str::<PatchFile>(json)
                .unwrap()
                .into_patch()
        };
        let patch =
            read(r#"{"schema_version": 1, "resonator": {"engine": "modal", "damping": 7.0}}"#)
                .unwrap();
        let expected = Patch {
            resonator: ResonatorPatch {
                engine: ResonatorEngine::Modal,
                damping: 1.0,
                ..ResonatorPatch::default()
            },
            ..Patch::default()
        };
        assert_eq!(patch, expected);
        assert_eq!(read(r#"{"schema_version": 4}"#), None);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn patterns_are_in_a_file_only_if_there_are_any() {
        let json = |program: &Program| serde_json::to_string(&PatchFile::from(program)).unwrap();
        let mut program = Program::default();
        assert_eq!(
            json(&program),
            serde_json::to_string(&PatchFile::from(&program.patch)).unwrap()
        );
        program
            .patterns
            .selected_mut()
            .apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::for_note(50),
            });
        let file: PatchFile = serde_json::from_str(&json(&program)).unwrap();
        assert_eq!(file.schema_version, PATTERNS_SCHEMA_VERSION);
        assert_eq!(file.into_program(), Some(program));
    }
}
