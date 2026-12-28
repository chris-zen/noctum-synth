//! Prophet '08 NRPN parameter maps and program-field layout.

use noctum_core::{
    REV2_SHAPE_MOD_CENTER,
    dsp::{MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ},
    math::F32,
};

use crate::{
    instrument::{
        AmpParam, ArpParam, AuxEnvParam, DedicatedModSource, EnvId, EnvParam, FilterParam,
        HesperParam, LayerParam, LfoParam, LfoSlot, LfoSyncDivision, LfoSyncRaw, ModDestination,
        ModRoute, ModSource, ModulationParam, OscParam, OscSlot, ParamId, VoiceParam,
        units::{
            FILTER_CUTOFF_RAW_MAX, attack_decay_seconds, cutoff_raw_to_hz, key_track_from_raw,
            release_seconds, shape_mod_from_raw,
        },
    },
    prophet_08::midi::ids::*,
};

const P08_LFO_FREE_RATE_MAX: u16 = 150;

#[derive(Clone, Copy)]
pub(super) struct ProgramField {
    value_offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum MidiUpdate {
    Param(ParamId, f32),
    Modulation {
        route: ModRoute,
        parameter: ModulationParam,
    },
}

/// Program-field offsets from the
/// [Prophet '08 User's Guide, Program Parameter Data](https://www.sequential.com/downloads/prophet_keyboard/doc/Prophet_08_Manual_v1.3.pdf).
pub(super) fn program_field(number: u16, layer_offset: usize) -> Option<ProgramField> {
    if number > 119 {
        return None;
    }
    Some(ProgramField {
        value_offset: usize::from(number) + layer_offset,
    })
}

pub(super) fn program_nrpn_value(raw: &[u8], number: u16, layer_offset: usize) -> Option<u16> {
    let field = program_field(number, layer_offset)?;
    raw.get(field.value_offset).map(|value| u16::from(*value))
}

pub(super) fn unit(raw: u16, max: u16) -> f32 {
    f32::from(raw.min(max)) / f32::from(max)
}

pub(super) fn bipolar(raw: u16, max: u16) -> f32 {
    unit(raw, max) * 2.0 - 1.0
}

pub(super) fn ranged(raw: u16, raw_max: u16, min: f32, max: f32) -> f32 {
    min + unit(raw, raw_max) * (max - min)
}

pub(super) fn logarithmic(raw: u16, raw_max: u16, min: f32, max: f32) -> f32 {
    min * F32(max / min).powf(F32(unit(raw, raw_max))).as_f32()
}

/// Raw destination order from the
/// [Prophet '08 User's Guide, Modulation Destinations](https://www.sequential.com/downloads/prophet_keyboard/doc/Prophet_08_Manual_v1.3.pdf).
const MOD_DESTINATIONS: [ModDestination; 44] = [
    ModDestination::Off,
    ModDestination::Osc1Frequency,
    ModDestination::Osc2Frequency,
    ModDestination::OscAllFrequency,
    ModDestination::OscMix,
    ModDestination::NoiseLevel,
    ModDestination::Osc1ShapeMod,
    ModDestination::Osc2ShapeMod,
    ModDestination::OscAllShapeMod,
    ModDestination::FilterCutoff,
    ModDestination::FilterResonance,
    ModDestination::FilterAudioMod,
    ModDestination::Vca,
    ModDestination::Pan,
    ModDestination::Lfo1Frequency,
    ModDestination::Lfo2Frequency,
    ModDestination::Lfo3Frequency,
    ModDestination::Lfo4Frequency,
    ModDestination::LfoAllFrequency,
    ModDestination::Lfo1Amount,
    ModDestination::Lfo2Amount,
    ModDestination::Lfo3Amount,
    ModDestination::Lfo4Amount,
    ModDestination::LfoAllAmount,
    ModDestination::LpFilterEnvAmount,
    ModDestination::AmpEnvAmount,
    ModDestination::Env3Amount,
    ModDestination::EnvAllAmount,
    ModDestination::LpFilterAttack,
    ModDestination::VcaAttack,
    ModDestination::Env3Attack,
    ModDestination::EnvAllAttack,
    ModDestination::LpFilterDecay,
    ModDestination::VcaDecay,
    ModDestination::Env3Decay,
    ModDestination::EnvAllDecay,
    ModDestination::LpFilterRelease,
    ModDestination::VcaRelease,
    ModDestination::Env3Release,
    ModDestination::EnvAllRelease,
    ModDestination::Mod1Amount,
    ModDestination::Mod2Amount,
    ModDestination::Mod3Amount,
    ModDestination::Mod4Amount,
];

pub(super) fn p08_mod_destination(raw: u16) -> ModDestination {
    MOD_DESTINATIONS
        .get(usize::from(raw.min(43)))
        .copied()
        .unwrap_or(ModDestination::Off)
}

pub(super) fn p08_lfo_waveform(raw: u16) -> f32 {
    match raw.min(4) {
        0 => 0.0,
        1 => 2.0,
        2 => 1.0,
        3 => 3.0,
        4 => 4.0,
        _ => 0.0,
    }
}

pub(super) fn p08_lfo_rate_hz(raw: u16) -> f32 {
    logarithmic(
        raw.min(P08_LFO_FREE_RATE_MAX),
        P08_LFO_FREE_RATE_MAX,
        MIN_LFO_RATE_HZ,
        MAX_LFO_RATE_HZ,
    )
}

pub(super) fn emit_osc_shape(emit: &mut impl FnMut(MidiUpdate), osc1: bool, raw: u16) {
    let (enabled_param, waveform_param, shape_param) = if osc1 {
        (
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
        )
    } else {
        (
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape),
        )
    };
    emit(MidiUpdate::Param(enabled_param, f32::from(raw != 0)));
    if raw == 0 {
        return;
    }
    match raw {
        1 => {
            emit(MidiUpdate::Param(waveform_param, 0.0));
            emit(MidiUpdate::Param(shape_param, REV2_SHAPE_MOD_CENTER));
        }
        2 => {
            emit(MidiUpdate::Param(waveform_param, 2.0));
            emit(MidiUpdate::Param(shape_param, REV2_SHAPE_MOD_CENTER));
        }
        3 => {
            emit(MidiUpdate::Param(waveform_param, 1.0));
            emit(MidiUpdate::Param(shape_param, REV2_SHAPE_MOD_CENTER));
        }
        _ => {
            emit(MidiUpdate::Param(waveform_param, 3.0));
            emit(MidiUpdate::Param(
                shape_param,
                shape_mod_from_raw(raw.saturating_sub(4)),
            ));
        }
    }
}

pub(super) fn map_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MidiUpdate)) {
    match number {
        NRPN_OSC1_FREQUENCY => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
            f32::from(raw.min(120)),
        )),
        NRPN_OSC1_FINE_TUNE => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune),
            f32::from(raw.min(100)) - 50.0,
        )),
        NRPN_OSC1_SHAPE => emit_osc_shape(emit, true, raw.min(103)),
        NRPN_OSC1_GLIDE => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
            unit(raw, 127),
        )),
        NRPN_OSC1_KEYBOARD => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::KeyTrack),
            f32::from(raw != 0),
        )),
        NRPN_OSC2_FREQUENCY => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
            f32::from(raw.min(120)),
        )),
        NRPN_OSC2_FINE_TUNE => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune),
            f32::from(raw.min(100)) - 50.0,
        )),
        NRPN_OSC2_SHAPE => emit_osc_shape(emit, false, raw.min(103)),
        NRPN_OSC2_GLIDE => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
            unit(raw, 127),
        )),
        NRPN_OSC2_KEYBOARD => emit(MidiUpdate::Param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::KeyTrack),
            f32::from(raw != 0),
        )),
        NRPN_HARD_SYNC => emit(MidiUpdate::Param(
            ParamId::hesper(HesperParam::HardSync),
            f32::from(raw != 0),
        )),
        NRPN_GLIDE_MODE => emit(MidiUpdate::Param(
            ParamId::Voice(VoiceParam::GlideMode),
            f32::from(raw.min(3)),
        )),
        NRPN_OSC_SLOP => emit(MidiUpdate::Param(
            ParamId::hesper(HesperParam::Slop),
            unit(raw, 5),
        )),
        NRPN_OSC_MIX => emit(MidiUpdate::Param(
            ParamId::hesper(HesperParam::Mix),
            unit(raw, 127),
        )),
        NRPN_NOISE_LEVEL => emit(MidiUpdate::Param(
            ParamId::hesper(HesperParam::NoiseLevel),
            unit(raw, 127),
        )),
        NRPN_FILTER_CUTOFF => emit(MidiUpdate::Param(
            ParamId::Filter(FilterParam::Cutoff),
            cutoff_raw_to_hz(raw.min(FILTER_CUTOFF_RAW_MAX)),
        )),
        NRPN_FILTER_RESONANCE => emit(MidiUpdate::Param(
            ParamId::Filter(FilterParam::Resonance),
            unit(raw, 127),
        )),
        NRPN_FILTER_KEY_TRACK => emit(MidiUpdate::Param(
            ParamId::Filter(FilterParam::KeyTrack),
            key_track_from_raw(raw),
        )),
        NRPN_FILTER_AUDIO_MOD => emit(MidiUpdate::Param(
            ParamId::Filter(FilterParam::AudioMod),
            unit(raw, 127),
        )),
        NRPN_FILTER_POLES => emit(MidiUpdate::Param(
            ParamId::Filter(FilterParam::Poles),
            f32::from(raw != 0),
        )),
        NRPN_FILTER_ENV_AMOUNT => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            bipolar(raw, 254),
        )),
        NRPN_FILTER_VELOCITY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Velocity),
            unit(raw, 127),
        )),
        NRPN_FILTER_EG_DELAY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        )),
        NRPN_FILTER_EG_ATTACK => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Attack),
            attack_decay_seconds(raw),
        )),
        NRPN_FILTER_EG_DECAY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Decay),
            attack_decay_seconds(raw),
        )),
        NRPN_FILTER_EG_SUSTAIN => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Sustain),
            unit(raw, 127),
        )),
        NRPN_FILTER_EG_RELEASE => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Filter, EnvParam::Release),
            release_seconds(raw),
        )),
        NRPN_VCA_INITIAL_LEVEL => emit(MidiUpdate::Param(
            ParamId::Amp(AmpParam::Level),
            unit(raw, 127),
        )),
        NRPN_PAN_SPREAD => emit(MidiUpdate::Param(
            ParamId::Amp(AmpParam::PanSpread),
            unit(raw, 127),
        )),
        NRPN_PROGRAM_VOLUME => emit(MidiUpdate::Param(
            ParamId::Layer(LayerParam::ProgramVolume),
            unit(raw, 127),
        )),
        NRPN_AMP_ENV_AMOUNT => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            unit(raw, 127),
        )),
        NRPN_AMP_VELOCITY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            unit(raw, 127),
        )),
        NRPN_AMP_EG_DELAY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        )),
        NRPN_AMP_EG_ATTACK => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            attack_decay_seconds(raw),
        )),
        NRPN_AMP_EG_DECAY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            attack_decay_seconds(raw),
        )),
        NRPN_AMP_EG_SUSTAIN => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            unit(raw, 127),
        )),
        NRPN_AMP_EG_RELEASE => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            release_seconds(raw),
        )),
        NRPN_LFO_BLOCK_START..=NRPN_LFO_BLOCK_END => map_lfo_nrpn(number, raw, emit),
        NRPN_AUX_EG_DESTINATION => emit(MidiUpdate::Param(
            ParamId::AuxEnv(AuxEnvParam::Destination),
            p08_mod_destination(raw).index() as f32,
        )),
        NRPN_AUX_EG_AMOUNT => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Amount),
            bipolar(raw, 254),
        )),
        NRPN_AUX_EG_VELOCITY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Velocity),
            unit(raw, 127),
        )),
        NRPN_AUX_EG_DELAY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        )),
        NRPN_AUX_EG_ATTACK => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Attack),
            attack_decay_seconds(raw),
        )),
        NRPN_AUX_EG_DECAY => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Decay),
            attack_decay_seconds(raw),
        )),
        NRPN_AUX_EG_SUSTAIN => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Sustain),
            unit(raw, 127),
        )),
        NRPN_AUX_EG_RELEASE => emit(MidiUpdate::Param(
            ParamId::Env(EnvId::Aux, EnvParam::Release),
            release_seconds(raw),
        )),
        NRPN_KEY_MODE => emit(MidiUpdate::Param(
            ParamId::Voice(VoiceParam::KeyMode),
            f32::from(raw.min(5)),
        )),
        NRPN_UNISON_MODE => {
            let (mode, detune) = match raw.min(4) {
                0 => (crate::instrument::UnisonMode::V1, 0.0),
                1 => (crate::instrument::UnisonMode::V8, 0.0),
                2 => (crate::instrument::UnisonMode::V8, 16.0 / 3.0),
                3 => (crate::instrument::UnisonMode::V8, 32.0 / 3.0),
                _ => (crate::instrument::UnisonMode::V8, 16.0),
            };
            emit(MidiUpdate::Param(
                ParamId::Voice(VoiceParam::UnisonMode),
                mode.index() as f32,
            ));
            emit(MidiUpdate::Param(
                ParamId::Voice(VoiceParam::UnisonDetune),
                detune,
            ));
        }
        // The Prophet '08 arpeggiator values are already in internal index order.
        NRPN_ARP_MODE => emit(MidiUpdate::Param(
            ParamId::Arp(ArpParam::Mode),
            f32::from(raw.min(3)),
        )),
        NRPN_ARP_ENABLED => emit(MidiUpdate::Param(
            ParamId::Arp(ArpParam::Enabled),
            f32::from(raw != 0),
        )),
        NRPN_AUX_EG_LOOP => emit(MidiUpdate::Param(
            ParamId::AuxEnv(AuxEnvParam::Loop),
            f32::from(raw != 0),
        )),
        NRPN_UNISON_ENABLED => emit(MidiUpdate::Param(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            f32::from(raw != 0),
        )),
        NRPN_PITCH_BEND_RANGE => emit(MidiUpdate::Param(
            ParamId::Voice(VoiceParam::PitchBendRange),
            f32::from(raw.min(12)),
        )),
        NRPN_FREE_MOD_START..=NRPN_FREE_MOD_END => map_free_mod_nrpn(number, raw, emit),
        NRPN_DEDICATED_MOD_START..=NRPN_DEDICATED_MOD_END => {
            map_dedicated_mod_nrpn(number, raw, emit)
        }
        _ => {}
    }
}

pub(super) fn map_lfo_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MidiUpdate)) {
    let lfo = usize::from((number - NRPN_LFO_BLOCK_START) / NRPN_LFO_FIELD_COUNT);
    let field = (number - NRPN_LFO_BLOCK_START) % NRPN_LFO_FIELD_COUNT;
    let params = [
        [
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
        ],
        [
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::KeySync),
        ],
        [
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::KeySync),
        ],
        [
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::KeySync),
        ],
    ];
    let clock_sync = [
        ParamId::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync),
        ParamId::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync),
        ParamId::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync),
        ParamId::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync),
    ];
    let sync_division = [
        ParamId::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision),
        ParamId::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision),
        ParamId::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision),
        ParamId::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision),
    ];
    match field {
        0 => {
            let synced = raw > P08_LFO_FREE_RATE_MAX;
            emit(MidiUpdate::Param(clock_sync[lfo], f32::from(synced)));
            if synced {
                emit(MidiUpdate::Param(
                    sync_division[lfo],
                    LfoSyncDivision::from_p08_raw(raw).index() as f32,
                ));
            } else {
                emit(MidiUpdate::Param(params[lfo][0], p08_lfo_rate_hz(raw)));
            }
        }
        1 => emit(MidiUpdate::Param(params[lfo][1], p08_lfo_waveform(raw))),
        2 => emit(MidiUpdate::Param(params[lfo][2], unit(raw, 127))),
        3 => emit(MidiUpdate::Param(
            params[lfo][3],
            p08_mod_destination(raw).index() as f32,
        )),
        _ => emit(MidiUpdate::Param(params[lfo][4], f32::from(raw != 0))),
    }
}

pub(super) fn map_free_mod_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MidiUpdate)) {
    let index = usize::from((number - NRPN_FREE_MOD_START) / 3);
    let parameter = match (number - NRPN_FREE_MOD_START) % 3 {
        0 => ModulationParam::Source(ModSource::from_index(usize::from(raw.min(20)))),
        1 => ModulationParam::Amount(bipolar(raw, 254)),
        _ => ModulationParam::Destination(p08_mod_destination(raw)),
    };
    emit(MidiUpdate::Modulation {
        route: ModRoute::Free(index),
        parameter,
    });
}

pub(super) fn map_dedicated_mod_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MidiUpdate)) {
    let index = usize::from((number - NRPN_DEDICATED_MOD_START) / 2);
    let Some(source) = DedicatedModSource::ALL.get(index) else {
        return;
    };
    let parameter = if (number - NRPN_DEDICATED_MOD_START).is_multiple_of(2) {
        ModulationParam::Amount(bipolar(raw, 254))
    } else {
        ModulationParam::Destination(p08_mod_destination(raw))
    };
    emit(MidiUpdate::Modulation {
        route: ModRoute::Dedicated(*source),
        parameter,
    });
}
