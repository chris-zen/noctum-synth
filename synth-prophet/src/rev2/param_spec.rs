//! Host-facing metadata for every [`ParamId`].
//!
//! [`ParamId`] is a compact address space. Hosts that describe parameters to a
//! person or an agent (labels, ranges, units, choice lists) read them here, so
//! every host agrees on the value each [`ControlMessage::SetParam`] carries.
//!
//! Values use the same units as [`LayerPatch::set_param`]: real units for
//! times and frequencies, `0.0`/`1.0` for toggles, and the choice index for
//! enumerations. Defaults are not stored in the table; [`ParamId::default_value`]
//! reads them from [`LayerPatch::default`] so they cannot drift.
//!
//! [`ControlMessage::SetParam`]: crate::rev2::ControlMessage::SetParam

use synth_core::{
    ClockDivision, KeyMode,
    dsp::{MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ, envelope::MIN_TIME_SECONDS},
};

use crate::rev2::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EffectType, EnvId, EnvParam, FilterParam,
    GlideMode, GlobalParam, LayerPatch, LfoParam, LfoSlot, LfoSyncDivision, ModDestination,
    OscParam, OscSlot, ParamId, Rev2Param, SequencerParam, UnisonMode, VoiceParam,
    units::{
        ENVELOPE_ATTACK_DECAY_MAX_SECONDS, ENVELOPE_RELEASE_MAX_SECONDS, FILTER_KEY_TRACK_MAX,
    },
};

/// Number of [`ParamId`] variants.
pub const PARAM_COUNT: usize = 110;

/// Lowest filter cutoff in Hz (Rev2 raw 0, rounded down).
const CUTOFF_MIN_HZ: f32 = 2.0;
/// Highest filter cutoff in Hz (Rev2 raw 164, rounded up).
const CUTOFF_MAX_HZ: f32 = 26_600.0;
/// Upper bound of the Rev2 Shape Mod control (raw 99).
const SHAPE_MOD_MAX: f32 = 0.99;
/// Delay stage maximum shared by all three envelopes.
const ENVELOPE_DELAY_MAX_SECONDS: f32 = 5.0;

/// Metadata for one [`ParamId`].
#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    pub id: ParamId,
    /// Stable snake_case identifier for text protocols, e.g. `filter_cutoff`.
    pub key: &'static str,
    pub group: ParamGroup,
    pub kind: ParamKind,
    pub min: f32,
    pub max: f32,
    /// One-sentence description in sound-designer language.
    pub description: &'static str,
    /// True for aliases and no-op ids that hosts should not list.
    pub hidden: bool,
}

impl ParamSpec {
    /// Clamps `value` into range; toggles become `0.0`/`1.0` and choices a whole index.
    pub fn clamp(&self, value: f32) -> f32 {
        match self.kind {
            ParamKind::Continuous(_) => value.clamp(self.min, self.max),
            ParamKind::Toggle => {
                if value >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            ParamKind::Choice { .. } => round_half_up(value.clamp(self.min, self.max)),
        }
    }

    /// Limits `value` to `min..=max` without snapping toggles or choices.
    ///
    /// This is the check [`LayerPatch::set_param`] applies to everything it
    /// stores; [`Self::clamp`] additionally normalises toggles and choices for
    /// hosts that display the result. NaN is returned unchanged: callers
    /// decide what an absent value means.
    pub fn bound(&self, value: f32) -> f32 {
        value.clamp(self.min, self.max)
    }

    /// Label of choice `index`, or `None` for non-choice parameters and bad indices.
    pub fn choice_label(&self, index: usize) -> Option<&'static str> {
        match self.kind {
            ParamKind::Choice { count, label } if index < count => Some(label(index)),
            _ => None,
        }
    }

    /// Index of the choice whose label matches `text`, ignoring ASCII case.
    pub fn choice_index(&self, text: &str) -> Option<usize> {
        match self.kind {
            ParamKind::Choice { count, label } => {
                (0..count).find(|&index| label(index).eq_ignore_ascii_case(text))
            }
            _ => None,
        }
    }

    pub const fn choice_count(&self) -> usize {
        match self.kind {
            ParamKind::Choice { count, .. } => count,
            _ => 0,
        }
    }
}

/// How a parameter value is interpreted.
#[derive(Debug, Clone, Copy)]
pub enum ParamKind {
    /// Any value in `min..=max`, measured in the given unit.
    Continuous(ParamUnit),
    /// Off (`0.0`) or on (`1.0`).
    Toggle,
    /// One of `count` choices addressed by index `0..count`.
    Choice {
        count: usize,
        label: fn(usize) -> &'static str,
    },
}

/// Unit of a [`ParamKind::Continuous`] value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamUnit {
    /// Unipolar amount, `0.0..=1.0` unless the range says otherwise.
    Amount,
    /// Bipolar amount, `-1.0..=1.0`.
    Bipolar,
    Hz,
    Seconds,
    Cents,
    Semitones,
    /// Oscillator note index (one step per semitone).
    NoteIndex,
    Bpm,
    /// Keyboard-tracking multiplier, `1.0` = unity.
    Multiplier,
}

impl ParamUnit {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Amount | Self::Bipolar => "",
            Self::Hz => "Hz",
            Self::Seconds => "s",
            Self::Cents => "cents",
            Self::Semitones => "semitones",
            Self::NoteIndex => "note",
            Self::Bpm => "BPM",
            Self::Multiplier => "x",
        }
    }
}

/// Front-panel section a parameter belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamGroup {
    Oscillator1,
    Oscillator2,
    Mixer,
    Voicing,
    Filter,
    FilterEnvelope,
    Amplifier,
    AmpEnvelope,
    AuxEnvelope,
    Lfo1,
    Lfo2,
    Lfo3,
    Lfo4,
    Effects,
    Clock,
    Arpeggiator,
    Sequencer,
}

impl ParamGroup {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Oscillator1 => "oscillator_1",
            Self::Oscillator2 => "oscillator_2",
            Self::Mixer => "mixer",
            Self::Voicing => "voicing",
            Self::Filter => "filter",
            Self::FilterEnvelope => "filter_envelope",
            Self::Amplifier => "amplifier",
            Self::AmpEnvelope => "amp_envelope",
            Self::AuxEnvelope => "aux_envelope",
            Self::Lfo1 => "lfo_1",
            Self::Lfo2 => "lfo_2",
            Self::Lfo3 => "lfo_3",
            Self::Lfo4 => "lfo_4",
            Self::Effects => "effects",
            Self::Clock => "clock",
            Self::Arpeggiator => "arpeggiator",
            Self::Sequencer => "sequencer",
        }
    }
}

/// Metadata for `id`.
pub fn spec(id: ParamId) -> &'static ParamSpec {
    &SPECS[id.index()]
}

/// Looks up a parameter by its [`ParamSpec::key`], ignoring ASCII case.
pub fn from_key(key: &str) -> Option<ParamId> {
    SPECS
        .iter()
        .find(|spec| spec.key.eq_ignore_ascii_case(key))
        .map(|spec| spec.id)
}

/// Value `id` has in [`LayerPatch::default`].
pub fn default_value(id: ParamId) -> f32 {
    let mut found = 0.0;
    LayerPatch::default().for_each_param(|param, value| {
        if param == id {
            found = value;
        }
    });
    found
}

fn round_half_up(value: f32) -> f32 {
    let floor = value as i32 as f32;
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

const fn continuous(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    unit: ParamUnit,
    min: f32,
    max: f32,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        id,
        key,
        group,
        kind: ParamKind::Continuous(unit),
        min,
        max,
        description,
        hidden: false,
    }
}

const fn amount(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    description: &'static str,
) -> ParamSpec {
    continuous(id, key, group, ParamUnit::Amount, 0.0, 1.0, description)
}

const fn bipolar(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    description: &'static str,
) -> ParamSpec {
    continuous(id, key, group, ParamUnit::Bipolar, -1.0, 1.0, description)
}

const fn seconds(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    max: f32,
    description: &'static str,
) -> ParamSpec {
    continuous(
        id,
        key,
        group,
        ParamUnit::Seconds,
        MIN_TIME_SECONDS,
        max,
        description,
    )
}

const fn delay(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    description: &'static str,
) -> ParamSpec {
    continuous(
        id,
        key,
        group,
        ParamUnit::Seconds,
        0.0,
        ENVELOPE_DELAY_MAX_SECONDS,
        description,
    )
}

const fn toggle(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        id,
        key,
        group,
        kind: ParamKind::Toggle,
        min: 0.0,
        max: 1.0,
        description,
        hidden: false,
    }
}

const fn choice(
    id: ParamId,
    key: &'static str,
    group: ParamGroup,
    count: usize,
    label: fn(usize) -> &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        id,
        key,
        group,
        kind: ParamKind::Choice { count, label },
        min: 0.0,
        max: (count - 1) as f32,
        description,
        hidden: false,
    }
}

const fn hidden(spec: ParamSpec) -> ParamSpec {
    ParamSpec {
        hidden: true,
        ..spec
    }
}

fn label_from(labels: &'static [&'static str], index: usize) -> &'static str {
    labels.get(index).copied().unwrap_or("")
}

fn osc_waveform_label(index: usize) -> &'static str {
    label_from(&["Saw", "Saw+Tri", "Triangle", "Pulse"], index)
}

fn filter_poles_label(index: usize) -> &'static str {
    label_from(&["2 Pole", "4 Pole"], index)
}

fn pan_mod_mode_label(index: usize) -> &'static str {
    label_from(&["Alternate", "Fixed"], index)
}

fn lfo_waveform_label(index: usize) -> &'static str {
    label_from(
        &["Triangle", "Saw", "Reverse Saw", "Square", "Sample & Hold"],
        index,
    )
}

/// Labels follow [`synth_core::ArpMode::index`], not `ArpMode::ALL` (Assign is 3).
fn arp_mode_label(index: usize) -> &'static str {
    label_from(&["Up", "Down", "Up/Down", "Assign", "Random"], index)
}

fn arp_range_label(index: usize) -> &'static str {
    label_from(&["1 Octave", "2 Octaves", "3 Octaves"], index)
}

fn arp_repeats_label(index: usize) -> &'static str {
    label_from(&["1", "2", "3"], index)
}

fn arp_sustain_mode_label(index: usize) -> &'static str {
    label_from(&["Arp Hold", "Sustain", "Arp Hold Momentary"], index)
}

fn sequencer_type_label(index: usize) -> &'static str {
    label_from(&["Gated", "Polyphonic"], index)
}

fn gated_mode_label(index: usize) -> &'static str {
    label_from(
        &[
            "Normal",
            "No Reset",
            "No Gate",
            "No Gate No Reset",
            "Key Step",
        ],
        index,
    )
}

fn glide_mode_label(index: usize) -> &'static str {
    GlideMode::from_index(index).name()
}

fn key_mode_label(index: usize) -> &'static str {
    KeyMode::from_index(index).name()
}

fn unison_mode_label(index: usize) -> &'static str {
    UnisonMode::from_index(index).name()
}

fn clock_division_label(index: usize) -> &'static str {
    ClockDivision::from_index(index).name()
}

fn lfo_sync_division_label(index: usize) -> &'static str {
    LfoSyncDivision::from_index(index).name()
}

fn mod_destination_label(index: usize) -> &'static str {
    ModDestination::from_index(index).name()
}

fn effect_type_label(index: usize) -> &'static str {
    EffectType::from_index(index).name()
}

const OSC_FREQUENCY: &str = "Coarse pitch in semitone steps. With keyboard tracking on, 24 plays \
                             the key's own pitch (36 = +1 octave, 12 = -1 octave); with it off \
                             the pitch is fixed at MIDI note value + 12.";
const OSC_FINE: &str = "Fine detune in cents.";
const OSC_SHAPE: &str = "Pulse width / waveform morph; 0.5 is square or neutral.";
const OSC_LEVEL: &str = "Oscillator output level before the mixer.";
const OSC_ENABLED: &str = "Turns the oscillator on or off.";
const OSC2_ENABLED: &str = "Turns oscillator 2 on. It is off in the init patch; raise osc_mix \
                            as well to hear it.";
const OSC_WAVEFORM: &str = "Starting waveform: saw, saw+triangle, triangle, or pulse.";
const OSC_NOTE_RESET: &str = "Restarts the oscillator phase on every note for repeatable attacks.";
const OSC_KEYBOARD: &str = "Oscillator pitch follows the keyboard; off gives a fixed pitch drone.";
const OSC_GLIDE: &str = "Per-oscillator glide rate or time (0 = none); see glide_mode.";
const ENV_SUSTAIN: &str = "Level held while the key is down, after decay.";
const LFO_RATE: &str = "Free-running LFO rate in Hz (used when clock sync is off).";
const LFO_DEPTH: &str = "LFO amount, applied before its destination and before any matrix \
                         route from this LFO; 0 silences both. Not a percentage: 1.0 is 127 \
                         semitones on Filter Cutoff (0.1 = 12.7) and 15.875 semitones on \
                         oscillator pitch (0.76 = one octave).";
const LFO_WAVEFORM: &str = "LFO shape. Triangle and Sample & Hold are bipolar (-1..1). Saw \
                            (rises from 0), Reverse Saw (falls from 1) and Square (high first) \
                            are unipolar (0..1).";
const LFO_DESTINATION: &str = "What the LFO modulates directly. The depth cannot be negative; \
                               use a matrix route with a negative amount to invert.";
const LFO_CLOCK_SYNC: &str = "Uses the sync division instead of the rate, timed from the layer \
                              bpm and clock_divide.";
const LFO_SYNC_DIVISION: &str = "LFO period in clock steps when clock sync is on: 32 Steps is \
                                 one cycle every 32 steps (slow), 1/16 Step is 16 cycles per \
                                 step (fast).";
const LFO_KEY_SYNC: &str = "Restarts the LFO at the start of its cycle on every note, including \
                            sequencer and arpeggiator steps. Off: it runs freely and is not \
                            aligned to the transport.";

#[rustfmt::skip]
static SPECS: [ParamSpec; PARAM_COUNT] = {
    use ParamGroup as G;
    use ParamId as P;
    [
        choice(P::rev2_osc(OscSlot::Osc1, OscParam::Waveform), "osc1_waveform", G::Oscillator1, 4, osc_waveform_label, OSC_WAVEFORM),
        toggle(P::rev2_osc(OscSlot::Osc1, OscParam::Enabled), "osc1_enabled", G::Oscillator1, OSC_ENABLED),
        continuous(P::rev2_osc(OscSlot::Osc1, OscParam::Pitch), "osc1_frequency", G::Oscillator1, ParamUnit::NoteIndex, 0.0, 120.0, OSC_FREQUENCY),
        continuous(P::rev2_osc(OscSlot::Osc1, OscParam::FineTune), "osc1_fine_tune", G::Oscillator1, ParamUnit::Cents, -50.0, 50.0, OSC_FINE),
        continuous(P::rev2_osc(OscSlot::Osc1, OscParam::Shape), "osc1_shape_mod", G::Oscillator1, ParamUnit::Amount, 0.0, SHAPE_MOD_MAX, OSC_SHAPE),
        amount(P::rev2_osc(OscSlot::Osc1, OscParam::Level), "osc1_level", G::Oscillator1, OSC_LEVEL),
        choice(P::rev2_osc(OscSlot::Osc2, OscParam::Waveform), "osc2_waveform", G::Oscillator2, 4, osc_waveform_label, OSC_WAVEFORM),
        toggle(P::rev2_osc(OscSlot::Osc2, OscParam::Enabled), "osc2_enabled", G::Oscillator2, OSC2_ENABLED),
        continuous(P::rev2_osc(OscSlot::Osc2, OscParam::Pitch), "osc2_frequency", G::Oscillator2, ParamUnit::NoteIndex, 0.0, 120.0, OSC_FREQUENCY),
        continuous(P::rev2_osc(OscSlot::Osc2, OscParam::FineTune), "osc2_fine_tune", G::Oscillator2, ParamUnit::Cents, -50.0, 50.0, OSC_FINE),
        continuous(P::rev2_osc(OscSlot::Osc2, OscParam::Shape), "osc2_shape_mod", G::Oscillator2, ParamUnit::Amount, 0.0, SHAPE_MOD_MAX, OSC_SHAPE),
        amount(P::rev2_osc(OscSlot::Osc2, OscParam::Level), "osc2_level", G::Oscillator2, OSC_LEVEL),
        amount(P::rev2(Rev2Param::Mix), "osc_mix", G::Mixer, "Balance between oscillator 1 (0) and oscillator 2 (1)."),
        amount(P::rev2(Rev2Param::SubLevel), "sub_osc_level", G::Mixer, "Sub oscillator level, one octave below oscillator 1, for bass weight."),
        amount(P::rev2(Rev2Param::NoiseLevel), "noise_level", G::Mixer, "White noise level for breath, percussion, or texture."),
        toggle(P::rev2(Rev2Param::HardSync), "hard_sync", G::Mixer, "Restarts oscillator 1 every time oscillator 2 starts a cycle (oscillator 2 is the master). Needs osc2_enabled; tune oscillator 1 above oscillator 2 for sync sweeps."),
        amount(P::rev2(Rev2Param::Slop), "osc_slop", G::Mixer, "Random pitch drift per voice for analog-style instability; 0 is perfectly stable."),
        toggle(P::rev2_osc(OscSlot::Osc1, OscParam::NoteReset), "osc1_note_reset", G::Oscillator1, OSC_NOTE_RESET),
        toggle(P::rev2_osc(OscSlot::Osc2, OscParam::NoteReset), "osc2_note_reset", G::Oscillator2, OSC_NOTE_RESET),
        toggle(P::rev2_osc(OscSlot::Osc1, OscParam::KeyTrack), "osc1_keyboard_on", G::Oscillator1, OSC_KEYBOARD),
        toggle(P::rev2_osc(OscSlot::Osc2, OscParam::KeyTrack), "osc2_keyboard_on", G::Oscillator2, OSC_KEYBOARD),
        amount(P::rev2_osc(OscSlot::Osc1, OscParam::Glide), "osc1_glide", G::Oscillator1, OSC_GLIDE),
        amount(P::rev2_osc(OscSlot::Osc2, OscParam::Glide), "osc2_glide", G::Oscillator2, OSC_GLIDE),
        continuous(P::Filter(FilterParam::Cutoff), "filter_cutoff", G::Filter, ParamUnit::Hz, CUTOFF_MIN_HZ, CUTOFF_MAX_HZ, "Low-pass cutoff in Hz; lower is darker. Everything that modulates it (envelope, key track, LFO, matrix) works in semitones."),
        amount(P::Filter(FilterParam::Resonance), "filter_resonance", G::Filter, "Emphasis at the cutoff. The 4-pole filter self-oscillates from about 0.71."),
        choice(P::Filter(FilterParam::Poles), "filter_poles", G::Filter, 2, filter_poles_label, "Filter slope: gentle 2-pole (12 dB/oct) or steep 4-pole (24 dB/oct)."),
        continuous(P::Filter(FilterParam::KeyTrack), "filter_key_track", G::Filter, ParamUnit::Multiplier, 0.0, FILTER_KEY_TRACK_MAX, "How much the cutoff follows the keyboard: 0 keeps it fixed, 1.0 tracks pitch exactly."),
        bipolar(P::Env(EnvId::Filter, EnvParam::Amount), "filter_env_amount", G::Filter, "Filter envelope depth: positive opens the filter with the envelope, negative closes it, 0 leaves the cutoff alone."),
        amount(P::Env(EnvId::Filter, EnvParam::Velocity), "filter_velocity", G::Filter, "How much velocity scales the filter envelope."),
        amount(P::Filter(FilterParam::AudioMod), "filter_audio_mod", G::Filter, "Audio-rate cutoff modulation from oscillator 1 for aggressive, inharmonic tones."),
        delay(P::Env(EnvId::Filter, EnvParam::Delay), "filter_eg_delay", G::FilterEnvelope, "Wait before the filter envelope attack starts."),
        seconds(P::Env(EnvId::Filter, EnvParam::Attack), "filter_eg_attack", G::FilterEnvelope, ENVELOPE_ATTACK_DECAY_MAX_SECONDS, "Filter envelope attack time."),
        seconds(P::Env(EnvId::Filter, EnvParam::Decay), "filter_eg_decay", G::FilterEnvelope, ENVELOPE_ATTACK_DECAY_MAX_SECONDS, "Filter envelope decay time; short values give plucks."),
        amount(P::Env(EnvId::Filter, EnvParam::Sustain), "filter_eg_sustain", G::FilterEnvelope, ENV_SUSTAIN),
        seconds(P::Env(EnvId::Filter, EnvParam::Release), "filter_eg_release", G::FilterEnvelope, ENVELOPE_RELEASE_MAX_SECONDS, "Filter envelope release time after key up."),
        amount(P::Amp(AmpParam::Level), "vca_initial_level", G::Amplifier, "VCA level with no envelope, for drones; usually 0."),
        amount(P::Env(EnvId::Amp, EnvParam::Amount), "amp_env_amount", G::Amplifier, "Amplifier envelope depth; usually 1."),
        amount(P::Env(EnvId::Amp, EnvParam::Velocity), "amp_velocity", G::Amplifier, "How much velocity scales loudness."),
        delay(P::Env(EnvId::Amp, EnvParam::Delay), "amp_eg_delay", G::AmpEnvelope, "Wait before the amplifier envelope attack starts."),
        seconds(P::Env(EnvId::Amp, EnvParam::Attack), "amp_eg_attack", G::AmpEnvelope, ENVELOPE_ATTACK_DECAY_MAX_SECONDS, "Amplifier attack time; short for percussive, long for pads."),
        seconds(P::Env(EnvId::Amp, EnvParam::Decay), "amp_eg_decay", G::AmpEnvelope, ENVELOPE_ATTACK_DECAY_MAX_SECONDS, "Amplifier decay time towards the sustain level."),
        amount(P::Env(EnvId::Amp, EnvParam::Sustain), "amp_eg_sustain", G::AmpEnvelope, ENV_SUSTAIN),
        seconds(P::Env(EnvId::Amp, EnvParam::Release), "amp_eg_release", G::AmpEnvelope, ENVELOPE_RELEASE_MAX_SECONDS, "Amplifier release time after key up."),
        choice(P::AuxEnv(AuxEnvParam::Destination), "aux_eg_destination", G::AuxEnvelope, ModDestination::COUNT, mod_destination_label, "What envelope 3 modulates."),
        bipolar(P::Env(EnvId::Aux, EnvParam::Amount), "aux_eg_amount", G::AuxEnvelope, "Envelope 3 depth on its destination."),
        amount(P::Env(EnvId::Aux, EnvParam::Velocity), "aux_eg_velocity", G::AuxEnvelope, "How much velocity scales envelope 3."),
        delay(P::Env(EnvId::Aux, EnvParam::Delay), "aux_eg_delay", G::AuxEnvelope, "Wait before the envelope 3 attack starts."),
        seconds(P::Env(EnvId::Aux, EnvParam::Attack), "aux_eg_attack", G::AuxEnvelope, ENVELOPE_ATTACK_DECAY_MAX_SECONDS, "Envelope 3 attack time."),
        seconds(P::Env(EnvId::Aux, EnvParam::Decay), "aux_eg_decay", G::AuxEnvelope, ENVELOPE_ATTACK_DECAY_MAX_SECONDS, "Envelope 3 decay time."),
        amount(P::Env(EnvId::Aux, EnvParam::Sustain), "aux_eg_sustain", G::AuxEnvelope, ENV_SUSTAIN),
        seconds(P::Env(EnvId::Aux, EnvParam::Release), "aux_eg_release", G::AuxEnvelope, ENVELOPE_RELEASE_MAX_SECONDS, "Envelope 3 release time."),
        toggle(P::AuxEnv(AuxEnvParam::Loop), "aux_eg_loop", G::AuxEnvelope, "Repeats envelope 3 while the key is held, like an LFO."),
        choice(P::Voice(VoiceParam::GlideMode), "glide_mode", G::Voicing, 4, glide_mode_label, "Fixed Rate scales glide time with interval; Fixed Time does not; Auto modes glide only when playing legato."),
        toggle(P::Voice(VoiceParam::GlideEnabled), "glide_enabled", G::Voicing, "Turns portamento on; set osc1_glide/osc2_glide for its rate."),
        choice(P::Voice(VoiceParam::KeyMode), "key_mode", G::Voicing, 6, key_mode_label, "Note priority for unison and mono playing; Retrigger variants restart envelopes on every note."),
        toggle(P::Voice(VoiceParam::UnisonEnabled), "unison_enabled", G::Voicing, "Stacks voices on each note for a fat mono sound."),
        choice(P::Voice(VoiceParam::UnisonMode), "unison_mode", G::Voicing, 17, unison_mode_label, "Voices per unison note, or Chord to play the stored chord."),
        continuous(P::Voice(VoiceParam::UnisonDetune), "unison_detune", G::Voicing, ParamUnit::Cents, 0.0, 16.0, "Detune spread between stacked unison voices in cents; only heard with unison_enabled."),
        continuous(P::Global(GlobalParam::Bpm), "bpm", G::Clock, ParamUnit::Bpm, 30.0, 250.0, "Layer tempo for the arpeggiator, sequencer, and synced LFOs."),
        choice(P::Global(GlobalParam::ClockDivide), "clock_divide", G::Clock, 13, clock_division_label, "Step length of the arpeggiator and sequencer relative to the beat."),
        continuous(P::Lfo(LfoSlot::Lfo1, LfoParam::Rate), "lfo1_rate", G::Lfo1, ParamUnit::Hz, MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ, LFO_RATE),
        amount(P::Lfo(LfoSlot::Lfo1, LfoParam::Depth), "lfo1_depth", G::Lfo1, LFO_DEPTH),
        choice(P::Lfo(LfoSlot::Lfo1, LfoParam::Waveform), "lfo1_waveform", G::Lfo1, 5, lfo_waveform_label, LFO_WAVEFORM),
        choice(P::Lfo(LfoSlot::Lfo1, LfoParam::Destination), "lfo1_destination", G::Lfo1, ModDestination::COUNT, mod_destination_label, LFO_DESTINATION),
        toggle(P::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync), "lfo1_clock_sync", G::Lfo1, LFO_CLOCK_SYNC),
        choice(P::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision), "lfo1_sync_division", G::Lfo1, 16, lfo_sync_division_label, LFO_SYNC_DIVISION),
        toggle(P::Lfo(LfoSlot::Lfo1, LfoParam::KeySync), "lfo1_key_sync", G::Lfo1, LFO_KEY_SYNC),
        continuous(P::Lfo(LfoSlot::Lfo2, LfoParam::Rate), "lfo2_rate", G::Lfo2, ParamUnit::Hz, MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ, LFO_RATE),
        amount(P::Lfo(LfoSlot::Lfo2, LfoParam::Depth), "lfo2_depth", G::Lfo2, LFO_DEPTH),
        choice(P::Lfo(LfoSlot::Lfo2, LfoParam::Waveform), "lfo2_waveform", G::Lfo2, 5, lfo_waveform_label, LFO_WAVEFORM),
        choice(P::Lfo(LfoSlot::Lfo2, LfoParam::Destination), "lfo2_destination", G::Lfo2, ModDestination::COUNT, mod_destination_label, LFO_DESTINATION),
        toggle(P::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync), "lfo2_clock_sync", G::Lfo2, LFO_CLOCK_SYNC),
        choice(P::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision), "lfo2_sync_division", G::Lfo2, 16, lfo_sync_division_label, LFO_SYNC_DIVISION),
        toggle(P::Lfo(LfoSlot::Lfo2, LfoParam::KeySync), "lfo2_key_sync", G::Lfo2, LFO_KEY_SYNC),
        continuous(P::Lfo(LfoSlot::Lfo3, LfoParam::Rate), "lfo3_rate", G::Lfo3, ParamUnit::Hz, MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ, LFO_RATE),
        amount(P::Lfo(LfoSlot::Lfo3, LfoParam::Depth), "lfo3_depth", G::Lfo3, LFO_DEPTH),
        choice(P::Lfo(LfoSlot::Lfo3, LfoParam::Waveform), "lfo3_waveform", G::Lfo3, 5, lfo_waveform_label, LFO_WAVEFORM),
        choice(P::Lfo(LfoSlot::Lfo3, LfoParam::Destination), "lfo3_destination", G::Lfo3, ModDestination::COUNT, mod_destination_label, LFO_DESTINATION),
        toggle(P::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync), "lfo3_clock_sync", G::Lfo3, LFO_CLOCK_SYNC),
        choice(P::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision), "lfo3_sync_division", G::Lfo3, 16, lfo_sync_division_label, LFO_SYNC_DIVISION),
        toggle(P::Lfo(LfoSlot::Lfo3, LfoParam::KeySync), "lfo3_key_sync", G::Lfo3, LFO_KEY_SYNC),
        continuous(P::Lfo(LfoSlot::Lfo4, LfoParam::Rate), "lfo4_rate", G::Lfo4, ParamUnit::Hz, MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ, LFO_RATE),
        amount(P::Lfo(LfoSlot::Lfo4, LfoParam::Depth), "lfo4_depth", G::Lfo4, LFO_DEPTH),
        choice(P::Lfo(LfoSlot::Lfo4, LfoParam::Waveform), "lfo4_waveform", G::Lfo4, 5, lfo_waveform_label, LFO_WAVEFORM),
        choice(P::Lfo(LfoSlot::Lfo4, LfoParam::Destination), "lfo4_destination", G::Lfo4, ModDestination::COUNT, mod_destination_label, LFO_DESTINATION),
        toggle(P::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync), "lfo4_clock_sync", G::Lfo4, LFO_CLOCK_SYNC),
        choice(P::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision), "lfo4_sync_division", G::Lfo4, 16, lfo_sync_division_label, LFO_SYNC_DIVISION),
        toggle(P::Lfo(LfoSlot::Lfo4, LfoParam::KeySync), "lfo4_key_sync", G::Lfo4, LFO_KEY_SYNC),
        toggle(P::Effect(EffectParam::Enabled), "effect_enabled", G::Effects, "Turns the layer effect on."),
        choice(P::Effect(EffectParam::Type), "effect_type", G::Effects, 13, effect_type_label, "Effect algorithm; effect_param1 and effect_param2 change meaning per algorithm. Delay Mono is clean but mono; DDL Stereo and BBD are stereo with saturating feedback."),
        amount(P::Effect(EffectParam::Mix), "effect_mix", G::Effects, "Dry/wet crossfade, not a send level: 0 is dry only, 1 is wet only."),
        toggle(P::Effect(EffectParam::ClockSync), "effect_clock_sync", G::Effects, "Syncs the three delays to the layer bpm; no effect on the other algorithms. effect_param1 then picks one of 11 beat divisions; a division longer than 1 s is halved until it fits, so it keeps its straight, dotted or triplet feel."),
        amount(P::Effect(EffectParam::Param1), "effect_param1", G::Effects, "First effect control: delay time (1-1000 ms, or a beat division per tenth when synced), modulation rate, drive, or cutoff, depending on the algorithm."),
        amount(P::Effect(EffectParam::Param2), "effect_param2", G::Effects, "Second effect control: feedback for the delays; depth, damping, tone, tracking, or output gain for the others."),
        hidden(amount(P::Voice(VoiceParam::AnalogDrift), "analog_drift", G::Mixer, "Alias of osc_slop.")),
        hidden(amount(P::Amp(AmpParam::Drive), "vca_drive", G::Amplifier, "Reserved; has no effect.")),
        amount(P::Amp(AmpParam::PanSpread), "pan_spread", G::Amplifier, "Stereo spread of voices across the field."),
        choice(P::Amp(AmpParam::PanModMode), "pan_mod_mode", G::Amplifier, 2, pan_mod_mode_label, "Alternate: pan modulation widens the voice spread; Fixed: it moves the whole program."),
        toggle(P::Arp(ArpParam::Enabled), "arp_enabled", G::Arpeggiator, "Turns the arpeggiator on; it plays held keys at the layer bpm and clock_divide (bypassed while the polyphonic sequencer runs)."),
        choice(P::Arp(ArpParam::Mode), "arp_mode", G::Arpeggiator, 5, arp_mode_label, "Arpeggio note order; Assign plays keys in the order they were pressed."),
        choice(P::Arp(ArpParam::Range), "arp_range", G::Arpeggiator, 3, arp_range_label, "Octaves the arpeggio spans."),
        choice(P::Arp(ArpParam::Repeats), "arp_repeats", G::Arpeggiator, 3, arp_repeats_label, "Times each arpeggio note repeats."),
        toggle(P::Arp(ArpParam::Relatch), "arp_relatch", G::Arpeggiator, "A new chord replaces the latched notes instead of adding to them."),
        toggle(P::Arp(ArpParam::Hold), "arp_hold", G::Arpeggiator, "Latches the arpeggio after keys are released."),
        toggle(P::Arp(ArpParam::BeatSync), "arp_beat_sync", G::Arpeggiator, "Starts new arpeggios on the next beat."),
        choice(P::Arp(ArpParam::SustainMode), "arp_sustain_mode", G::Arpeggiator, 3, arp_sustain_mode_label, "What the sustain pedal does while the arpeggiator runs."),
        choice(P::Sequencer(SequencerParam::Type), "sequencer_type", G::Sequencer, 2, sequencer_type_label, "Gated: 4 modulation tracks of 16 steps that advance while a key is held. Polyphonic: 64 note steps of up to 6 notes, with half-step gates and no glide."),
        choice(P::Sequencer(SequencerParam::GatedMode), "gated_sequencer_mode", G::Sequencer, 5, gated_mode_label, "Normal restarts on every key press and gates the envelopes. No Reset keeps its position. No Gate restarts on every key press and lets the keys gate the envelopes. Key Step advances one step per key press."),
        amount(P::Global(GlobalParam::ProgramVolume), "program_volume", G::Amplifier, "Layer volume, saved with the patch. Lower it when the output limiter engages; the app master volume is separate."),
        continuous(P::Voice(VoiceParam::PitchBendRange), "pitch_bend_range", G::Voicing, ParamUnit::Semitones, 0.0, 12.0, "Pitch bend range in semitones."),
    ]
};

#[cfg(test)]
mod tests {
    use synth_core::ArpMode;

    use crate::rev2::{
        ArpParam, FilterParam, GlobalParam, LayerPatch, ParamId,
        param_spec::{ParamKind, default_value, from_key, spec},
    };

    use super::SPECS;

    #[test]
    fn table_order_matches_param_id_discriminants() {
        for (index, id) in ParamId::ALL.iter().copied().enumerate() {
            assert_eq!(id.index(), index, "{id:?} is out of declaration order");
            assert_eq!(SPECS[index].id, id, "spec row {index} is not {id:?}");
        }
    }

    #[test]
    fn keys_are_unique_snake_case_and_resolve() {
        for (index, row) in SPECS.iter().enumerate() {
            assert!(
                row.key
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
                "{} is not snake_case",
                row.key
            );
            assert!(
                SPECS[..index].iter().all(|earlier| earlier.key != row.key),
                "duplicate key {}",
                row.key
            );
            assert_eq!(from_key(row.key), Some(row.id));
        }
        assert_eq!(
            from_key("FILTER_CUTOFF"),
            Some(ParamId::Filter(FilterParam::Cutoff))
        );
        assert_eq!(from_key("no_such_param"), None);
    }

    #[test]
    fn defaults_lie_inside_their_ranges() {
        for id in ParamId::ALL {
            let row = spec(id);
            let value = default_value(id);
            assert!(
                (row.min..=row.max).contains(&value),
                "{} default {value} outside {}..={}",
                row.key,
                row.min,
                row.max
            );
        }
    }

    #[test]
    fn default_values_round_trip_through_set_param() {
        let mut patch = LayerPatch::default();
        for id in ParamId::ALL {
            patch.set_param(id, default_value(id));
        }
        for id in ParamId::ALL {
            assert_eq!(
                emitted(&patch, id),
                emitted(&LayerPatch::default(), id),
                "{id:?}"
            );
        }
    }

    #[test]
    fn range_bounds_round_trip_through_set_param() {
        for id in ParamId::ALL {
            let row = spec(id);
            if row.hidden {
                continue;
            }
            for value in [row.min, row.max] {
                let mut patch = LayerPatch::default();
                patch.set_param(id, value);
                let read = emitted(&patch, id).unwrap();
                assert!(
                    (read - value).abs() <= value.abs() * 1e-6 + 1e-6,
                    "{} wrote {value} read {read}",
                    row.key
                );
            }
        }
    }

    #[test]
    fn choice_labels_cover_every_index() {
        for row in &SPECS {
            if let ParamKind::Choice { count, .. } = row.kind {
                assert_eq!(row.max, (count - 1) as f32, "{}", row.key);
                for index in 0..count {
                    let label = row.choice_label(index).unwrap();
                    assert!(!label.is_empty(), "{} choice {index} has no label", row.key);
                    assert_eq!(row.choice_index(label), Some(index), "{} {label}", row.key);
                }
                assert_eq!(row.choice_label(count), None);
            }
        }
    }

    #[test]
    fn arp_mode_labels_follow_index_not_all_order() {
        let row = spec(ParamId::Arp(ArpParam::Mode));
        for mode in ArpMode::ALL {
            let label = row.choice_label(mode.index()).unwrap();
            assert_eq!(ArpMode::from_index(row.choice_index(label).unwrap()), mode);
        }
        assert_eq!(row.choice_label(ArpMode::Assign.index()), Some("Assign"));
        assert_eq!(row.choice_label(ArpMode::Random.index()), Some("Random"));
    }

    #[test]
    fn cutoff_range_covers_the_rev2_panel() {
        let row = spec(ParamId::Filter(FilterParam::Cutoff));
        let panel_min = crate::rev2::units::cutoff_raw_to_hz(0);
        let panel_max = crate::rev2::units::filter_cutoff_max_hz();
        assert!(row.min <= panel_min && panel_min - row.min < 0.1);
        assert!(row.max >= panel_max && row.max - panel_max < 50.0);
    }

    #[test]
    fn clamp_snaps_toggles_and_choices() {
        assert_eq!(spec(ParamId::Arp(ArpParam::Enabled)).clamp(0.7), 1.0);
        assert_eq!(spec(ParamId::Arp(ArpParam::Enabled)).clamp(0.2), 0.0);
        assert_eq!(spec(ParamId::Arp(ArpParam::Mode)).clamp(2.6), 3.0);
        assert_eq!(spec(ParamId::Arp(ArpParam::Mode)).clamp(9.0), 4.0);
        assert_eq!(
            spec(ParamId::Filter(FilterParam::Resonance)).clamp(-1.0),
            0.0
        );
        assert_eq!(spec(ParamId::Global(GlobalParam::Bpm)).clamp(1000.0), 250.0);
    }

    fn emitted(patch: &LayerPatch, id: ParamId) -> Option<f32> {
        let mut found = None;
        patch.for_each_param(|param, value| {
            if param == id {
                found = Some(value);
            }
        });
        found
    }
}
