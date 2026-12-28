//! Machine-readable rules an agent needs before it designs a sound.
//!
//! `describe_synth` returns [`semantics`]; the long form is
//! [`SEMANTICS_GUIDE`], served as the `synth://guide/semantics` resource.
//! Numbers come from `noctum-hesper` where it exports them. The rest restate
//! private constants of the DSP code and name the file they come from, so a
//! change there has one place to update here.

use serde_json::{Value, json};

use noctum_core::dsp::{
    LfoWaveform, MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ, filter::SELF_OSC_RESONANCE_START,
};
use noctum_desktop_core::mcp::notes::note_name;
use noctum_hesper::instrument::{
    EffectParam, EffectType, EnvId, EnvParam, FilterParam, GatedSequencerMode, HesperParam,
    LayerParam, LfoParam, LfoSlot, LfoSyncDivision, ModDestination, ModSource, OscParam, OscSlot,
    ParamId,
    sequencer::model::{GATED_STEP_COUNT, GATED_TRACK_COUNT, POLY_LANE_COUNT, POLY_STEP_COUNT},
    units::{LFO_OSC_FREQ_SEMITONES_AT_FULL, MATRIX_OSC_FREQ_SEMITONES_AT_FULL},
};

use crate::mcp::{
    params::display_value,
    sequence::{GATED_MODES, gated_mode_name},
};

/// Bumped when a rule below changes meaning, so clients can tell.
pub const SEMANTICS_VERSION: u32 = 6;
/// Long-form reference served as `synth://guide/semantics`.
pub const SEMANTICS_GUIDE: &str = include_str!("semantics_guide.md");
const SEMANTICS_URI: &str = "synth://guide/semantics";

/// Filter-cutoff modulation at full depth, in semitones
/// (`LFO_CUTOFF_DEPTH_SEMITONES` in `noctum-hesper/src/instrument/voice/mod.rs`).
const CUTOFF_SEMITONES_AT_FULL: f32 = 127.0;
/// Filter-envelope depth on the cutoff at amount 1.0, in semitones
/// (`ENV_DEPTH_SEMITONES` in `noctum-core/src/dsp/filter/mod.rs`).
const FILTER_ENV_SEMITONES_AT_FULL: f32 = 158.75;
/// Envelope-time modulation at full depth, in Rev2 raw steps
/// (`PARAM_ENVELOPE_TIME_RAW_DEPTH` in `noctum-hesper/src/instrument/voice/param_mod.rs`).
const ENVELOPE_TIME_RAW_STEPS_AT_FULL: u8 = 127;
/// LFO-rate modulation at full depth, in octaves
/// (`LFO_RATE_MOD_OCTAVES` in `noctum-hesper/src/instrument/voice/mod.rs`).
const LFO_RATE_OCTAVES_AT_FULL: u8 = 4;
/// Semitones one gated step adds to a pitch destination
/// (`GatedDirect` in `noctum-hesper/src/instrument/voice/modulation.rs`).
const GATED_PITCH_SEMITONES_PER_STEP: f32 = 0.5;
/// Largest gated step value.
const GATED_VALUE_MAX: u8 = 125;
/// Beats a synced delay lasts for `effect_param1` = 0.0, 0.1 … 1.0
/// (`delay_seconds` in `noctum-hesper/src/instrument/effects.rs`).
const SYNCED_DELAY_BEATS: [(&str, f32); 11] = [
    ("4", 4.0),
    ("3", 3.0),
    ("2", 2.0),
    ("1.5", 1.5),
    ("1", 1.0),
    ("4/3", 4.0 / 3.0),
    ("0.75", 0.75),
    ("0.5", 0.5),
    ("1/3", 1.0 / 3.0),
    ("0.375", 0.375),
    ("0.25", 0.25),
];
/// Parameters shown as the init patch's starting point.
const INIT_PATCH_PARAMS: [ParamId; 22] = [
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
    ParamId::hesper(HesperParam::Mix),
    ParamId::hesper(HesperParam::SubLevel),
    ParamId::hesper(HesperParam::NoiseLevel),
    ParamId::Filter(FilterParam::Cutoff),
    ParamId::Filter(FilterParam::Resonance),
    ParamId::Filter(FilterParam::Poles),
    ParamId::Env(EnvId::Filter, EnvParam::Amount),
    ParamId::Env(EnvId::Amp, EnvParam::Attack),
    ParamId::Env(EnvId::Amp, EnvParam::Decay),
    ParamId::Env(EnvId::Amp, EnvParam::Sustain),
    ParamId::Env(EnvId::Amp, EnvParam::Release),
    ParamId::Env(EnvId::Amp, EnvParam::Velocity),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
    ParamId::Effect(EffectParam::Enabled),
    ParamId::Effect(EffectParam::Mix),
    ParamId::Layer(LayerParam::ProgramVolume),
];

/// The rules, as one compact JSON object.
pub fn semantics() -> Value {
    json!({
        "version": SEMANTICS_VERSION,
        "notes_and_layers": notes_and_layers(),
        "modulation": modulation(),
        "lfos": lfos(),
        "filter_and_oscillators": filter_and_oscillators(),
        "effects": effects(),
        "sequencers": sequencers(),
        "init_patch": init_patch(),
        "renders": renders(),
        "more": format!(
            "{SEMANTICS_URI} has these rules as text with worked examples; \
             synth://guide/sound-design has recipes."
        ),
    })
}

fn notes_and_layers() -> Value {
    json!({
        "middle_c": {
            "midi": 60,
            "mcp_name": note_name(60),
        },
        "mcp_note_range": format!("{} to {} (MIDI 0-127)", note_name(0), note_name(127)),
        "names": "MCP, the split point, the play controls, the pattern editor, the analysis views and the cutoff \
            note all call MIDI 60 C3. A name written in the common C4 = 60 convention lands one \
            octave high, so pass MIDI numbers when unsure; replies include them.",
        "osc_frequency": "osc1_frequency/osc2_frequency (0-120, shown C0-C10 on the knob) is a \
            panel index, not a MIDI note name: 24 plays the key's own pitch.",
        "source": "These names follow the Rev2 manual text; none was checked against a Rev2 \
            display.",
        "layers": "A program has layers A and B. normal: only the selected layer sounds. \
            stack: both sound on every key. split: A below the split point, B from it up.",
        "edit_layer": "edit_layer is the layer the app's knobs show. In normal mode it is also \
            the only audible layer; in stack and split both layers are audible whatever it is.",
        "omitted_layer": "A tool call without layer acts on the layer selected in the app, \
            with these exceptions: init_patch resets the whole program, both layers, while \
            get_patch and sequencer_transport cover every audible layer.",
        "volume": "program_volume is a per-layer parameter saved with the patch. \
            master_volume (set_layer_setup) is the app's output volume, not saved with the patch.",
    })
}

fn modulation() -> Value {
    let matrix_pitch = MATRIX_OSC_FREQ_SEMITONES_AT_FULL;
    let lfo_pitch = LFO_OSC_FREQ_SEMITONES_AT_FULL;
    json!({
        "routes": "Two kinds. Direct routes are ordinary parameters: lfoN_destination with \
            lfoN_depth, and aux_eg_destination with aux_eg_amount. Matrix routes are \
            set_modulation slots 1-8 and the dedicated mod_wheel, pressure, breath, velocity \
            and footswitch slots.",
        "matrix_amount": "-1..1; the signal is source x amount x the destination's full scale.",
        "pitch": {
            "matrix_semitones_at_full": matrix_pitch,
            "direct_lfo_semitones_at_full": lfo_pitch,
            "examples": format!(
                "Matrix amount 0.02 is about {:.2} semitones (vibrato); 0.19 is about one \
                 octave. Direct LFO depth 0.76 is about one octave ({:.1} semitones); 0.03 is \
                 about half a semitone. Env 3 direct to pitch uses the matrix scale.",
                0.02 * matrix_pitch,
                0.76 * lfo_pitch,
            ),
        },
        "filter_cutoff": {
            "semitones_at_full": CUTOFF_SEMITONES_AT_FULL,
            "filter_env_semitones_at_full": FILTER_ENV_SEMITONES_AT_FULL,
            "examples": format!(
                "Cutoff modulation is in semitones, not Hz, for direct and matrix routes alike. \
                 Depth or amount 0.08 is about {:.0} semitones, 0.1 is {:.1}, 0.5 is {:.1}. \
                 lfoN_depth is not a percentage. filter_env_amount reaches further: 0.1 is {:.1}.",
                0.08 * CUTOFF_SEMITONES_AT_FULL,
                0.1 * CUTOFF_SEMITONES_AT_FULL,
                0.5 * CUTOFF_SEMITONES_AT_FULL,
                0.1 * FILTER_ENV_SEMITONES_AT_FULL,
            ),
        },
        "direct_lfo": "lfoN_depth is unipolar 0..1 and cannot invert. To invert an LFO, leave \
            lfoN_destination Off and add a matrix route from that LFO with a negative amount; \
            lfoN_depth must stay above 0, because it scales the LFO before every route.",
        "direct_env3": "aux_eg_amount is bipolar -1..1; a negative amount inverts envelope 3.",
        "sources": ModSource::ALL
            .iter()
            .map(|source| {
                let (range, about) = source_signal(*source);
                json!({
                    "name": source.name(),
                    "range": range,
                    "supported": !is_silent_source(*source),
                    "about": about,
                })
            })
            .collect::<Vec<_>>(),
        "destination_scales": destination_scales(),
    })
}

/// True for sources that exist in the list but always produce zero.
pub fn is_silent_source(source: ModSource) -> bool {
    matches!(source, ModSource::Noise | ModSource::AudioOut)
}

/// Output range of a modulation source and what it follows.
fn source_signal(source: ModSource) -> (&'static str, &'static str) {
    match source {
        ModSource::Off => ("0", "No signal."),
        ModSource::Seq1 | ModSource::Seq2 | ModSource::Seq3 | ModSource::Seq4 => (
            "0..1 from gated tracks, -1..1 from other parameter rows",
            "Value of the first four parameter rows of the selected pattern: a gated track's \
             value / 125. Zero without such a row.",
        ),
        ModSource::Lfo1 | ModSource::Lfo2 | ModSource::Lfo3 | ModSource::Lfo4 => (
            "-1..1 or 0..1 by waveform",
            "LFO output already scaled by lfoN_depth; zero while that depth is 0.",
        ),
        ModSource::EnvLpf => ("0..1", "Filter envelope level."),
        ModSource::EnvVca => ("0..1", "Amplifier envelope level."),
        ModSource::Env3 => ("0..1", "Envelope 3 level, before aux_eg_amount."),
        ModSource::PitchBend => ("-1..1", "Pitch wheel position."),
        ModSource::ModWheel => ("0..1", "Mod wheel position."),
        ModSource::Pressure => ("0..1", "Channel aftertouch."),
        ModSource::Breath => ("0..1", "Breath controller."),
        ModSource::FootPedal => ("0..1", "Foot pedal."),
        ModSource::ExpressionPedal => ("0..1", "Expression pedal."),
        ModSource::Velocity => ("0..1", "Note velocity."),
        ModSource::NoteNumber => ("0..1", "MIDI note number / 128."),
        ModSource::Noise => ("0", "Not implemented: always zero."),
        ModSource::Dc => ("1", "Constant 1, for a fixed offset."),
        ModSource::AudioOut => ("0", "Not implemented: always zero."),
    }
}

/// Destinations grouped by what a full-scale signal does to them.
fn destination_scales() -> Vec<Value> {
    let mut groups: Vec<(DestinationScale, Vec<&'static str>)> = Vec::new();
    for destination in ModDestination::ALL {
        let scale = DestinationScale::of(destination);
        match groups.iter_mut().find(|(group, _)| *group == scale) {
            Some((_, names)) => names.push(destination.name()),
            None => groups.push((scale, vec![destination.name()])),
        }
    }
    groups
        .into_iter()
        .map(|(scale, names)| json!({ "destinations": names, "full_scale": scale.about() }))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DestinationScale {
    Off,
    Pitch,
    Cutoff,
    AddsToParameter,
    LfoRate,
    LfoAmount,
    EnvelopeAmount,
    EnvelopeTime,
    MatrixAmount,
    EffectParameter,
}

impl DestinationScale {
    fn of(destination: ModDestination) -> Self {
        use ModDestination as D;
        match destination {
            D::Off => Self::Off,
            D::Osc1Frequency | D::Osc2Frequency | D::OscAllFrequency => Self::Pitch,
            D::FilterCutoff => Self::Cutoff,
            D::OscMix
            | D::NoiseLevel
            | D::SubOscLevel
            | D::Osc1ShapeMod
            | D::Osc2ShapeMod
            | D::OscAllShapeMod
            | D::FilterResonance
            | D::FilterAudioMod
            | D::Vca
            | D::Pan
            | D::OscSlop => Self::AddsToParameter,
            D::Lfo1Frequency
            | D::Lfo2Frequency
            | D::Lfo3Frequency
            | D::Lfo4Frequency
            | D::LfoAllFrequency => Self::LfoRate,
            D::Lfo1Amount | D::Lfo2Amount | D::Lfo3Amount | D::Lfo4Amount | D::LfoAllAmount => {
                Self::LfoAmount
            }
            D::LpFilterEnvAmount | D::AmpEnvAmount | D::Env3Amount | D::EnvAllAmount => {
                Self::EnvelopeAmount
            }
            D::LpFilterAttack
            | D::VcaAttack
            | D::Env3Attack
            | D::EnvAllAttack
            | D::LpFilterDecay
            | D::VcaDecay
            | D::Env3Decay
            | D::EnvAllDecay
            | D::LpFilterRelease
            | D::VcaRelease
            | D::Env3Release
            | D::EnvAllRelease => Self::EnvelopeTime,
            D::Mod1Amount
            | D::Mod2Amount
            | D::Mod3Amount
            | D::Mod4Amount
            | D::Mod5Amount
            | D::Mod6Amount
            | D::Mod7Amount
            | D::Mod8Amount => Self::MatrixAmount,
            D::FxMix | D::FxParam1 | D::FxParam2 => Self::EffectParameter,
        }
    }

    fn about(self) -> String {
        match self {
            Self::Off => "No effect.".into(),
            Self::Pitch => format!(
                "Semitones: {MATRIX_OSC_FREQ_SEMITONES_AT_FULL} from a matrix or Env 3 route, \
                 {LFO_OSC_FREQ_SEMITONES_AT_FULL} from a direct LFO route."
            ),
            Self::Cutoff => format!("{CUTOFF_SEMITONES_AT_FULL} semitones of cutoff."),
            Self::AddsToParameter => {
                "Added to the 0..1 parameter (1.0 covers its whole range).".into()
            }
            Self::LfoRate => format!(
                "{LFO_RATE_OCTAVES_AT_FULL} octaves of LFO rate; ignored while that LFO is \
                 clock-synced."
            ),
            Self::LfoAmount => "Added to lfoN_depth, clamped to 0..1.".into(),
            Self::EnvelopeAmount => "Added to the envelope amount parameter.".into(),
            Self::EnvelopeTime => format!(
                "{ENVELOPE_TIME_RAW_STEPS_AT_FULL} Hesper panel steps of the envelope time \
                 (the whole knob)."
            ),
            Self::MatrixAmount => "Added to the amount of that matrix slot.".into(),
            Self::EffectParameter => {
                "Added to effect_mix, effect_param1 or effect_param2, clamped to 0..1; averaged \
                 over the voices."
                    .into()
            }
        }
    }
}

fn lfos() -> Value {
    json!({
        "count": 4,
        "free_rate_hz": [MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ],
        "waveforms": LFO_WAVEFORMS
            .iter()
            .map(|waveform| {
                let (range, start) = lfo_shape(*waveform);
                json!({
                    "name": ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform).spec().choice_label(waveform.index()),
                    "polarity": if is_bipolar(*waveform) { "bipolar" } else { "unipolar" },
                    "range": range,
                    "cycle": start,
                })
            })
            .collect::<Vec<_>>(),
        "depth": "lfoN_depth scales the LFO output before the direct route and before any \
            matrix route that uses the LFO as a source; 0 silences both.",
        "key_sync": "lfoN_key_sync is on by default: every note-on restarts that voice's LFO at \
            the start of its cycle. Sequencer and arpeggiator steps are note-ons, so they \
            restart it too.",
        "free_running": "With key sync off the LFO keeps running while the synth is silent and \
            is not aligned to the sequencer or transport start. There is no start-phase \
            control.",
        "clock_sync": {
            "rule": "lfoN_clock_sync replaces lfoN_rate with lfoN_sync_division. A step is one \
                clock_divide step at the layer bpm. The labels count steps per cycle, so the \
                larger the number the slower the LFO: '32 Steps' is one cycle every 32 steps, \
                '1/16 Step' is 16 cycles per step.",
            "divisions": LfoSyncDivision::ALL
                .iter()
                .map(|division| json!({
                    "label": division.name(),
                    "cycles_per_step": round3(division.cycles_per_step()),
                }))
                .collect::<Vec<_>>(),
        },
    })
}

const LFO_WAVEFORMS: [LfoWaveform; 5] = [
    LfoWaveform::Triangle,
    LfoWaveform::Saw,
    LfoWaveform::ReverseSaw,
    LfoWaveform::Square,
    LfoWaveform::SampleAndHold,
];

fn is_bipolar(waveform: LfoWaveform) -> bool {
    matches!(waveform, LfoWaveform::Triangle | LfoWaveform::SampleAndHold)
}

/// Output range and cycle shape of an LFO waveform at depth 1.
fn lfo_shape(waveform: LfoWaveform) -> (&'static str, &'static str) {
    match waveform {
        LfoWaveform::Triangle => (
            "-1..1",
            "Starts at 0, rises to 1, falls to -1, returns to 0.",
        ),
        LfoWaveform::Saw => ("0..1", "Starts at 0 and rises to 1, then jumps back."),
        LfoWaveform::ReverseSaw => ("0..1", "Starts at 1 and falls to 0, then jumps back."),
        LfoWaveform::Square => ("0 or 1", "1 for the first half of the cycle, then 0."),
        LfoWaveform::SampleAndHold => ("-1..1", "A new random value once per cycle."),
    }
}

fn filter_and_oscillators() -> Value {
    json!({
        "filter_cutoff": "filter_cutoff is in Hz. Everything that modulates it (envelope, key \
            track, LFOs, matrix) works in semitones.",
        "self_oscillation": format!(
            "With filter_poles '4 Pole' the filter starts to self-oscillate at filter_resonance \
             about {SELF_OSC_RESONANCE_START}; above that it sings at the cutoff pitch."
        ),
        "hard_sync": "hard_sync restarts oscillator 1 every time oscillator 2 starts a cycle: \
            oscillator 2 is the master and sets the pitch you hear from oscillator 1. It needs \
            osc2_enabled true and is ignored while oscillator 2 is off. For the classic sync \
            sweep tune oscillator 1 above oscillator 2 and move osc1_frequency (or modulate \
            'Osc 1 Freq'). Oscillator 2 sounds only as far as osc_mix lets it.",
        "osc2": "osc2_enabled is false in the init patch and osc_mix is 0 (oscillator 1 only). \
            Turn it on and raise osc_mix (0.5 = equal). With osc2_frequency left at 24 it \
            doubles oscillator 1 in unison; detune it or move it an octave.",
        "osc_slop": "osc_slop is random pitch drift per voice, 0..1. analog_drift is a hidden \
            alias of it.",
        "vca_drive": "vca_drive is hidden and does nothing; it is not a sound-design control.",
    })
}

fn effects() -> Value {
    json!({
        "per_layer": "One effect per layer, chosen by effect_type and switched by \
            effect_enabled. Turning it on or off, or changing effect_type, fades the wet \
            signal over 10 ms; effect_mix and both params move smoothly (5 ms).",
        "mix": "effect_mix is a dry/wet crossfade, not a send level: 0 is dry only and 1 is wet \
            only. No algorithm's wet signal has the dry sound in it, so values above 0.5 thin \
            the direct sound. The phasers and flangers need the dry sound to make their \
            notches, which are deepest at 0.5. The crossfade has equal power (at 0.5 dry and \
            wet are both at 0.71), except for Distortion and HP Filter, which cross linearly \
            (both at 0.5).",
        "clock_sync": "effect_clock_sync changes only the three delays. It does nothing for \
            the chorus, phasers, flangers, reverb, ring mod, distortion or HP filter.",
        "synced_delay": {
            "rule": "With effect_clock_sync on, effect_param1 is rounded to the nearest tenth \
                and picks a length in beats (quarter notes at the layer bpm; clock_divide does \
                not matter). A length over 1 s is halved until it fits.",
            "divisions": SYNCED_DELAY_BEATS
                .iter()
                .enumerate()
                .map(|(index, (label, beats))| json!({
                    "effect_param1": round3(index as f32 / 10.0),
                    "beats": label,
                    "seconds_at_120_bpm": round3(fit_delay_seconds(beats * 0.5)),
                }))
                .collect::<Vec<_>>(),
        },
        "free_delay": "With effect_clock_sync off, effect_param1 0..1 is 1 to 1000 ms.",
        "delay_feedback": "For the three delays effect_param2 is feedback.",
        "algorithms": EffectType::ALL
            .iter()
            .map(|effect| {
                let (param1, param2, about) = effect_controls(*effect);
                json!({
                    "name": effect.name(),
                    "effect_param1": param1,
                    "effect_param2": param2,
                    "about": about,
                })
            })
            .collect::<Vec<_>>(),
    })
}

/// A synced delay longer than one second is halved until it fits.
fn fit_delay_seconds(mut seconds: f32) -> f32 {
    while seconds > 1.0 {
        seconds *= 0.5;
    }
    seconds
}

/// What `effect_param1` and `effect_param2` do for `effect`, and its character
/// (the algorithms in `noctum-hesper/src/instrument/effects.rs`).
fn effect_controls(effect: EffectType) -> (&'static str, &'static str, &'static str) {
    const DELAY_TIME: &str = "Delay time: 1-1000 ms, or a beat division when clock-synced.";
    match effect {
        EffectType::DelayMono => (
            DELAY_TIME,
            "Feedback 0-0.85.",
            "Clean feedback with no saturation, but it sums left and right to mono and puts \
             the same echo on both channels, so it narrows a wide sound.",
        ),
        EffectType::DdlStereo => (
            DELAY_TIME,
            "Feedback 0-0.85, soft-clipped.",
            "True stereo: left and right keep their own delay lines. The feedback goes through \
             tanh at gain 1.4, so repeats distort, and above effect_param2 about 0.84 they \
             build up until the clipper holds them. A new delay time crossfades in over \
             35 ms without changing pitch; changes under 8 samples are ignored.",
        ),
        EffectType::Bbd => (
            DELAY_TIME,
            "Feedback 0-0.78, soft-clipped.",
            "True stereo with the same tanh feedback clipper, plus a fixed one-pole low-pass \
             that makes every repeat darker than the last. A new delay time glides in, bending \
             the repeats' pitch like an analogue delay, so an LFO up to about 8 Hz on \
             effect_param1 sweeps it smoothly.",
        ),
        EffectType::Chorus => (
            "Rate 0.05-7.55 Hz.",
            "Depth: 1-13 ms of sweep around an 18 ms delay, scaled down at faster rates.",
            "The right channel runs a quarter cycle behind the left. Above about 0.37 Hz the \
             depth range shrinks so the pitch swing stays within half a semitone. Wet is the \
             delayed signal only; use effect_mix about 0.5.",
        ),
        EffectType::PhaserHigh => (
            "Sweep rate 0.03-5.53 Hz.",
            "Sweep depth.",
            "Six all-pass stages with fixed feedback 0.82. Wet is the all-pass output \
             only; use effect_mix about 0.5.",
        ),
        EffectType::PhaserLow => (
            "Sweep rate 0.03-5.53 Hz.",
            "Sweep depth.",
            "Six all-pass stages with fixed feedback 0.35. Wet is the all-pass output \
             only; use effect_mix about 0.5.",
        ),
        EffectType::PhaserMst => (
            "Sweep rate 0.03-5.53 Hz.",
            "Sweep depth.",
            "Six all-pass stages with fixed feedback 0.58. Wet is the all-pass output \
             only; use effect_mix about 0.5.",
        ),
        EffectType::Flanger1 => (
            "Rate 0.03-4.03 Hz.",
            "Depth: 0.2-2.9 ms of sweep either side of a 3 ms delay.",
            "Fixed feedback 0.72. As loud as the dry signal on average, with resonances up \
             to 8 dB above it. The right channel runs half a cycle apart. Wet is the delayed signal only; use \
             effect_mix about 0.5.",
        ),
        EffectType::Flanger2 => (
            "Rate 0.03-4.03 Hz.",
            "Depth: 0.2-2.9 ms of sweep either side of a 3 ms delay.",
            "No feedback, so it is gentler than Flanger 1. The right channel runs half a cycle \
             apart. Wet is the delayed signal only; use effect_mix about 0.5.",
        ),
        EffectType::Reverb => (
            "Decay: comb feedback 0.70-0.94.",
            "Tail low-pass 640-4160 Hz; higher is brighter.",
            "The input is summed to mono; the tail is stereo.",
        ),
        EffectType::RingMod => (
            "Carrier 20-2000 Hz, or 0.25-4.25 times the lowest held note when tracking.",
            "0.5 or more makes the carrier track the lowest held note.",
            "Multiplies the signal by a sine carrier.",
        ),
        EffectType::Distortion => (
            "Drive: gain 1-41 into tanh.",
            "Tone: low-pass 230-6630 Hz; higher is brighter.",
            "Soft clipping, antialiased so high drive folds little below 8 kHz, followed by a \
             one-pole low-pass.",
        ),
        EffectType::HighPassFilter => (
            "Cutoff 20-12000 Hz on a logarithmic scale.",
            "Output gain 1-1.75 times. It is not resonance.",
            "One-pole high-pass.",
        ),
    }
}

fn sequencers() -> Value {
    json!({
        "patterns": {
            "about": "A layer plays patterns, drawn in the app or written with these tools. The \
                tools write the two kinds that a Prophet Rev2 has. Each goes into a pattern of \
                its own, and the selected pattern plays.",
            "other_patterns": "A pattern that uses more than a Hesper has still plays. get_sequence \
                says so under not_shown, and no tool replaces it.",
            "rate": "Steps take the layer's clock_divide when they are written. Changing it later \
                changes only the arpeggiator: write the sequence again for another rate.",
        },
        "polyphonic": {
            "size": format!("1-{POLY_STEP_COUNT} steps of up to {POLY_LANE_COUNT} notes."),
            "gate": "Each note sounds for half a step, unless the next step is a tie.",
            "tie": "{\"tie\": true} holds the previous step's notes through this step.",
            "rest": "{} (no notes, no tie) is a rest. get_sequence shows it as \
                {\"rest\": true}, but set_sequence has no rest field: write {}.",
            "chords": "Several notes in one step play together.",
            "start": "The transport starts it and plays the notes as written. Keys sound on top and \
                do not transpose it.",
            "replace": "set_sequence replaces the whole polyphonic sequence and selects its \
                pattern.",
            "glide": "Sequencer notes never glide. glide_enabled affects played keys and \
                arpeggios only.",
            "unison": "With unison_enabled a step plays as one stacked voice: key_mode picks \
                the root when the step holds several notes.",
            "arpeggiator": "The arpeggiator is bypassed while the polyphonic sequencer runs.",
        },
        "gated": {
            "size": format!(
                "{GATED_TRACK_COUNT} tracks of up to {GATED_STEP_COUNT} steps; each track loops \
                 after its own last step."
            ),
            "values": format!(
                "0-{GATED_VALUE_MAX} or \"rest\". A value is {GATED_VALUE_MAX} = 1.0 at the \
                 destination (unipolar). 0 is a real value, not a rest."
            ),
            "rest": "A rest leaves the track's value where it was. On track 1 it also skips \
                the envelope gate for that step.",
            "pitch": format!(
                "On Osc 1 Freq, Osc 2 Freq and Osc All Freq each unit is \
                 {GATED_PITCH_SEMITONES_PER_STEP} semitone: 14 is 7 semitones, 24 is one \
                 octave, 48 is two."
            ),
            "destinations": "A modulation destination name, 'Off', or 'Slew'. Slew is allowed \
                on tracks 2 and 4 only: track 2 then smooths track 1 and track 4 smooths \
                track 3, and its step values set the glide time.",
            "gate": "Track 1 gates the envelopes for half of each step in the modes that gate.",
            "advance": "It advances only while a key is held. In Key Step mode it moves one \
                step per key press instead of following the clock.",
            "arpeggiator": "While the arpeggiator is on, only Key Step runs, one step per \
                arpeggiator note. The other modes are disabled.",
            "replace": "set_gated_sequence replaces only the tracks it lists and selects \
                their pattern.",
            "modes": GATED_MODES
                .into_iter()
                .map(|mode| {
                    json!({
                        "name": gated_mode_name(mode),
                        "restarts_on_each_key": mode.resets_on_key(),
                        "gates_envelopes": mode.gates_envelopes(),
                        "steps_per_key_press": mode == GatedSequencerMode::KeyStep,
                    })
                })
                .collect::<Vec<_>>(),
        },
    })
}

fn init_patch() -> Value {
    json!({
        "about": "init_patch keeps the patch name. One saw oscillator, oscillator 2 off, no sub \
            or noise, the filter fully open with no envelope amount, an organ-like amplifier \
            envelope, no LFO depth and no effect. Turn oscillator 2 on and raise osc_mix \
            yourself.",
        "values": INIT_PATCH_PARAMS
            .iter()
            .map(|id| {
                let spec = id.spec();
                (spec.key.to_owned(), display_value(spec, id.default_value()))
            })
            .collect::<serde_json::Map<String, Value>>(),
    })
}

fn renders() -> Value {
    json!({
        "offline": "render_preview renders in a private engine, not through the speakers. It \
            uses the patch and the app's engine settings but not master_volume.",
        "envelope_metrics": "The envelope numbers (attack, decay, sustain, release) describe \
            the whole render as one event. With use_sequencer, an arpeggio, or several notes \
            they are misleading: read onsets, rhythm and the spectrogram instead.",
        "pitch": "pitch is one estimate for the loudest part. Chords, a loud sub oscillator, \
            detune, hard sync and very short notes can fool it; confirm with strongest_partials \
            and the spectrogram.",
        "stereo": "A correlation near 1 means left and right carry the same signal. Delay Mono \
            and the reverb input are mono by design, so do not read a wide patch from a narrow \
            render or the reverse without checking the effect.",
        "level": "limiter_engaged means the layers were too hot before master_volume: lower \
            program_volume or the oscillator levels. master_volume comes after the limiter, so \
            it changes how loud the user hears the synth but never stops the limiter.",
    })
}

fn round3(value: f32) -> f64 {
    (f64::from(value) * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use noctum_hesper::instrument::{ModDestination, ModSource};

    use crate::mcp::semantics::{SEMANTICS_GUIDE, SEMANTICS_VERSION, semantics};

    #[test]
    fn every_section_is_present_and_versioned() {
        let rules = semantics();
        assert_eq!(rules["version"], SEMANTICS_VERSION);
        for section in [
            "notes_and_layers",
            "modulation",
            "lfos",
            "filter_and_oscillators",
            "effects",
            "sequencers",
            "init_patch",
            "renders",
        ] {
            assert!(rules[section].is_object(), "{section} missing");
        }
    }

    #[test]
    fn the_object_stays_small_enough_for_every_describe_call() {
        let size = semantics().to_string().len();
        assert!(size < 24_000, "semantics is {size} bytes");
    }

    #[test]
    fn middle_c_is_c3() {
        let middle_c = &semantics()["notes_and_layers"]["middle_c"];
        assert_eq!(middle_c["midi"], 60);
        assert_eq!(middle_c["mcp_name"], "C3");
    }

    #[test]
    fn only_noise_and_audio_out_are_marked_unsupported() {
        let rules = semantics();
        let sources = rules["modulation"]["sources"].as_array().unwrap();
        assert_eq!(sources.len(), ModSource::ALL.len());
        let unsupported: Vec<&str> = sources
            .iter()
            .filter(|source| source["supported"] == false)
            .map(|source| source["name"].as_str().unwrap())
            .collect();
        assert_eq!(unsupported, ["Noise", "Audio Out"]);
        let dc = sources
            .iter()
            .find(|source| source["name"] == "DC")
            .unwrap();
        assert_eq!(dc["range"], "1");
    }

    #[test]
    fn every_destination_has_a_scale() {
        let rules = semantics();
        let listed: usize = rules["modulation"]["destination_scales"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group["destinations"].as_array().unwrap().len())
            .sum();
        assert_eq!(listed, ModDestination::COUNT);
    }

    #[test]
    fn modulation_depths_are_in_semitones() {
        let modulation = &semantics()["modulation"];
        assert_eq!(modulation["pitch"]["matrix_semitones_at_full"], 63.5);
        assert_eq!(modulation["pitch"]["direct_lfo_semitones_at_full"], 15.875);
        assert_eq!(modulation["filter_cutoff"]["semitones_at_full"], 127.0);
        assert_eq!(
            modulation["filter_cutoff"]["filter_env_semitones_at_full"],
            158.75
        );
        let examples = modulation["filter_cutoff"]["examples"].as_str().unwrap();
        assert!(examples.contains("0.1 is 12.7"), "{examples}");
        assert!(examples.contains("not a percentage"), "{examples}");
    }

    #[test]
    fn lfo_waveforms_state_polarity_and_start() {
        let rules = semantics();
        let waveforms = rules["lfos"]["waveforms"].as_array().unwrap();
        let shape = |name: &str| {
            waveforms
                .iter()
                .find(|waveform| waveform["name"] == name)
                .unwrap_or_else(|| panic!("{name} missing"))
        };
        assert_eq!(shape("Triangle")["polarity"], "bipolar");
        assert_eq!(shape("Sample & Hold")["polarity"], "bipolar");
        for unipolar in ["Saw", "Reverse Saw", "Square"] {
            assert_eq!(shape(unipolar)["polarity"], "unipolar", "{unipolar}");
        }
        assert!(text(&shape("Reverse Saw")["cycle"]).starts_with("Starts at 1 and falls"));
        let divisions = rules["lfos"]["clock_sync"]["divisions"].as_array().unwrap();
        assert_eq!(divisions[0]["label"], "32 Steps");
        assert_eq!(divisions[0]["cycles_per_step"], 0.031);
        assert_eq!(divisions[15]["label"], "1/16 Step");
        assert_eq!(divisions[15]["cycles_per_step"], 16.0);
    }

    #[test]
    fn synced_delay_table_and_delay_characters_are_stated() {
        let effects = &semantics()["effects"];
        let divisions = effects["synced_delay"]["divisions"].as_array().unwrap();
        assert_eq!(divisions.len(), 11);
        assert_eq!(divisions[3]["effect_param1"], 0.3);
        assert_eq!(divisions[3]["beats"], "1.5");
        assert_eq!(divisions[3]["seconds_at_120_bpm"], 0.75);
        // 4 beats at 120 BPM is 2 s, halved to fit one second.
        assert_eq!(divisions[0]["seconds_at_120_bpm"], 1.0);
        let about = |name: &str| {
            text(
                &effects["algorithms"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|effect| effect["name"] == name)
                    .unwrap_or_else(|| panic!("{name} missing"))["about"],
            )
            .to_owned()
        };
        assert!(about("Delay Mono").contains("sums left and right to mono"));
        assert!(about("DDL Stereo").contains("tanh"));
        assert!(about("BBD").contains("low-pass"));
        assert!(text(&effects["clock_sync"]).contains("only the three delays"));
    }

    #[test]
    fn sequencer_limits_are_stated() {
        let sequencers = &semantics()["sequencers"];
        let poly = &sequencers["polyphonic"];
        assert!(text(&poly["glide"]).contains("never glide"));
        assert!(text(&poly["gate"]).contains("half a step"));
        assert!(text(&poly["rest"]).contains("write {}"));
        let gated = &sequencers["gated"];
        assert!(text(&gated["pitch"]).contains("14 is 7 semitones"));
        assert!(text(&gated["destinations"]).contains("tracks 2 and 4 only"));
        let modes = gated["modes"].as_array().unwrap();
        assert_eq!(modes.len(), 5);
        assert_eq!(modes[2]["name"], "No Gate");
        assert_eq!(modes[2]["gates_envelopes"], false);
        assert_eq!(modes[2]["restarts_on_each_key"], true);
        assert_eq!(modes[4]["restarts_on_each_key"], false);
        assert_eq!(modes[4]["steps_per_key_press"], true);
    }

    #[test]
    fn init_patch_reports_oscillator_two_off() {
        let init = &semantics()["init_patch"];
        assert_eq!(init["values"]["osc2_enabled"], false);
        assert_eq!(init["values"]["osc1_enabled"], true);
        assert_eq!(init["values"]["osc_mix"], 0.0);
        assert_eq!(init["values"]["lfo1_key_sync"], true);
    }

    #[test]
    fn hard_sync_and_volume_rules_are_stated() {
        let rules = semantics();
        let sync = text(&rules["filter_and_oscillators"]["hard_sync"]);
        assert!(sync.contains("restarts oscillator 1 every time oscillator 2"));
        assert!(sync.contains("osc2_enabled"));
        assert!(text(&rules["notes_and_layers"]["volume"]).contains("master_volume"));
        assert!(text(&rules["renders"]["level"]).contains("after the limiter"));
        assert!(text(&rules["renders"]["envelope_metrics"]).contains("use_sequencer"));
    }

    #[test]
    fn the_text_guide_carries_the_same_rules() {
        for phrase in [
            "C3 = middle C = MIDI 60",
            "127 semitones",
            "Starts at 1 and falls",
            "sums left and right to mono",
            "tanh",
            "never glide",
            "restarts oscillator 1 every time oscillator 2",
            "Noise",
            "Audio Out",
            "0.3 | 1.5",
        ] {
            assert!(SEMANTICS_GUIDE.contains(phrase), "guide lacks {phrase:?}");
        }
    }

    fn text(value: &Value) -> &str {
        value.as_str().unwrap_or_default()
    }
}
