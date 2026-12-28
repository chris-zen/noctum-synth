//! Shared Rev2 NRPN/CC parameter maps and program-image field layout.

use noctum_core::{
    ArpMode,
    dsp::{MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ},
    math::F32,
    midi::clock::MidiClockMode,
};

use crate::instrument::{
    AmpParam, ArpParam, AuxEnvParam, DedicatedModSource, EffectParam, EffectType, EnvId, EnvParam,
    FilterParam, GatedDestination, GatedSequencerMode, GatedStep, HesperParam, LayerMode,
    LayerParam, LfoParam, LfoSlot, LfoSyncDivision, LfoSyncRaw, MAX_SPLIT_POINT, ModDestination,
    ModRoute, ModSource, ModulationParam, OscParam, OscSlot, ParamId, PolyNote, PolyVelocity,
    SequenceUpdate, SequencerType, VoiceParam, master_volume_from_step,
    midi::{ids::*, program::layer_mode_from_raw},
    sequencer::model::{GATED_STEP_COUNT, POLY_STEP_COUNT},
    units::{
        FILTER_CUTOFF_RAW_MAX, MAX_BPM, MIDI_CC_STATUS_BASE, MIDI_CHANNEL_MASK, MIN_BPM,
        NRPN_RADIX, attack_decay_seconds, cutoff_raw_to_hz, key_track_from_raw, release_seconds,
        shape_mod_from_raw,
    },
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum MappedUpdate {
    Param(ParamId, f32),
    MasterVolume(f32),
    MidiClockMode(MidiClockMode),
    LayerMode(LayerMode),
    SplitPoint(u8),
    Modulation {
        route: ModRoute,
        parameter: ModulationParam,
    },
    Sequence(SequenceUpdate),
    SequencerRunning(bool),
    SequencerRecording(bool),
}

#[derive(Clone, Copy, Default)]
pub(super) struct LfoPairingState {
    lfo_rate_raw: [Option<u16>; 4],
    lfo_clock_sync: [bool; 4],
}

pub(super) struct ProgramField {
    value_offset: usize,
}

pub(super) fn program_field(number: u16, layer_offset: usize) -> Option<ProgramField> {
    // Appendix E documents the transport packing but not the internal program
    // image. These offsets are the Rev2 program-image layout, verified against
    // Sequential's [v1.0 factory bank](https://sequential.com/support/download/prophet-rev2-sounds/).
    // They are intentionally not NRPN indexes.
    const OFFSETS_0_TO_26: [usize; 27] = [
        0, 2, 4, 8, 10, 1, 3, 5, 9, 11, 17, 18, 21, 14, 16, 22, 23, 24, 25, 26, 32, 35, 38, 41, 44,
        47, 50,
    ];
    const OFFSETS_28_TO_64: [usize; 37] = [
        29, 28, 33, 36, 39, 42, 45, 48, 51, 53, 57, 61, 65, 69, 54, 58, 62, 66, 70, 55, 59, 63, 67,
        71, 56, 60, 64, 68, 72, 30, 34, 37, 40, 43, 46, 49, 52,
    ];

    let value_offset = match number {
        0..=26 => OFFSETS_0_TO_26[number as usize],
        28..=64 => OFFSETS_28_TO_64[(number - 28) as usize],
        65..=88 => {
            let route = usize::from((number - 65) / 3);
            match (number - 65) % 3 {
                0 => 77 + route,
                1 => 85 + route,
                _ => 93 + route,
            }
        }
        97 => 31,
        99 => 12,
        113 => 20,
        102 => 6,
        103 => 7,
        104 => 13,
        105..=108 => 73 + usize::from(number - 105),
        110 => 15,
        111 => 19,
        116..=125 => 101 + usize::from(number - 116),
        153 => 116,
        154 => 115,
        155 => 117,
        156 => 118,
        157 => 119,
        158 => 120,
        167 => 208,
        168 => 123,
        169 => 124,
        170 => 122,
        172 => 136,
        173 => 132,
        174 => 133,
        177 => 134,
        178 => 135,
        175 => 131,
        179 => 130,
        NRPN_GATED_MODE => 138,
        NRPN_SEQUENCER_TYPE => 139,
        NRPN_GATED_DESTINATION_START..=NRPN_GATED_DESTINATION_END => {
            111 + usize::from(number - NRPN_GATED_DESTINATION_START)
        }
        NRPN_GATED_STEP_START..=NRPN_GATED_STEP_END => {
            140 + usize::from(number - NRPN_GATED_STEP_START)
        }
        NRPN_POLY_NOTE_START..=NRPN_POLY_END => 256 + usize::from(number - NRPN_POLY_NOTE_START),
        _ => return None,
    };
    Some(ProgramField {
        value_offset: value_offset + layer_offset,
    })
}

pub(super) fn program_nrpn_value(raw: &[u8], number: u16, layer_offset: usize) -> Option<u16> {
    let field = program_field(number, layer_offset)?;
    raw.get(field.value_offset).map(|value| u16::from(*value))
}

pub(super) fn store_program_nrpn(raw: &mut [u8], number: u16, value: u16, layer_offset: usize) {
    let Some(field) = program_field(number, layer_offset) else {
        return;
    };
    if let Some(target) = raw.get_mut(field.value_offset) {
        *target = value.min(u16::from(u8::MAX)) as u8;
    }
}

pub(super) fn store_nrpn(raw: &mut [u8], messages: &[[u8; 3]], layer_offset: usize) {
    if messages.len() != 4 {
        return;
    }
    let number =
        usize::from(messages[0][2]) * usize::from(NRPN_RADIX) + usize::from(messages[1][2]);
    let value = u16::from(messages[2][2]) * NRPN_RADIX + u16::from(messages[3][2]);
    store_program_nrpn(raw, number as u16, value, layer_offset);
}

pub(super) fn emit_nrpn(channel: u8, number: u16, value: u16, emit: &mut impl FnMut([u8; 3])) {
    let status = MIDI_CC_STATUS_BASE | (channel & MIDI_CHANNEL_MASK);
    emit([
        status,
        CC_NRPN_MSB,
        ((number / NRPN_RADIX) & u16::from(0x7f_u8)) as u8,
    ]);
    emit([status, CC_NRPN_LSB, (number & u16::from(0x7f_u8)) as u8]);
    emit([
        status,
        CC_DATA_ENTRY_MSB,
        ((value / NRPN_RADIX) & u16::from(0x7f_u8)) as u8,
    ]);
    emit([
        status,
        CC_DATA_ENTRY_LSB,
        (value & u16::from(0x7f_u8)) as u8,
    ]);
}

pub(super) fn bool_raw(value: f32) -> u16 {
    u16::from(value >= 0.5)
}

pub(super) fn key_mode_raw(value: f32) -> u16 {
    match noctum_core::KeyMode::from_index(value as usize) {
        noctum_core::KeyMode::Low => 0,
        noctum_core::KeyMode::High => 1,
        noctum_core::KeyMode::Last => 2,
        noctum_core::KeyMode::LowRetrigger => 3,
        noctum_core::KeyMode::HighRetrigger => 4,
        noctum_core::KeyMode::LastRetrigger => 5,
    }
}

pub(super) fn key_mode_index(raw: u16) -> f32 {
    (match raw.min(5) {
        NRPN_OSC1_FREQUENCY => noctum_core::KeyMode::Low.index(),
        1 => noctum_core::KeyMode::High.index(),
        2 => noctum_core::KeyMode::Last.index(),
        3 => noctum_core::KeyMode::LowRetrigger.index(),
        4 => noctum_core::KeyMode::HighRetrigger.index(),
        _ => noctum_core::KeyMode::LastRetrigger.index(),
    }) as f32
}

pub(super) fn quantize(value: f32, min: f32, max: f32, raw_max: u16) -> u16 {
    F32((value.clamp(min, max) - min) / (max - min) * raw_max as f32)
        .round()
        .as_f32() as u16
}

pub(super) fn quantize_log(value: f32, min: f32, max: f32, raw_max: u16) -> u16 {
    let normalized = F32(value.clamp(min, max) / min).ln().as_f32() / F32(max / min).ln().as_f32();
    F32(normalized * raw_max as f32).round().as_f32() as u16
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

pub(super) fn emit_param(emit: &mut impl FnMut(MappedUpdate), param: ParamId, value: f32) {
    emit(MappedUpdate::Param(param, value));
}

pub(super) fn emit_osc_shape(emit: &mut impl FnMut(MappedUpdate), osc1: bool, raw: u16) {
    let (enabled_param, waveform_param) = if osc1 {
        (
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
        )
    } else {
        (
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
        )
    };
    emit_param(emit, enabled_param, f32::from(raw != 0));
    if raw != 0 {
        emit_param(
            emit,
            waveform_param,
            f32::from(raw.saturating_sub(1).min(3)),
        );
    }
}

pub(super) fn map_cc(controller: u8, raw: u8, emit: &mut impl FnMut(MappedUpdate)) -> bool {
    let raw = u16::from(raw);
    match controller {
        CC_EFFECT_TYPE => emit_effect_type(
            emit,
            F32(ranged(raw, 127, 0.0, 13.0)).round().as_f32() as u16,
        ),
        CC_GLIDE_MODE => emit_param(
            emit,
            ParamId::Voice(VoiceParam::GlideMode),
            f32::from(raw.min(3)),
        ),
        CC_MASTER_VOLUME | CC_MASTER_VOLUME_ALT => emit(MappedUpdate::MasterVolume(
            master_volume_from_step(raw.min(127) as u8),
        )),
        CC_SUB_OSC_LEVEL => {
            emit_param(emit, ParamId::hesper(HesperParam::SubLevel), unit(raw, 127))
        }
        CC_OSC_SLOP => emit_param(emit, ParamId::hesper(HesperParam::Slop), unit(raw, 127)),
        CC_PAN_MOD_MODE => emit_param(
            emit,
            ParamId::Amp(AmpParam::PanModMode),
            f32::from(raw >= 64),
        ),
        CC_EFFECT_PARAM1 => emit_param(emit, ParamId::Effect(EffectParam::Param1), unit(raw, 127)),
        CC_EFFECT_PARAM2 => emit_param(emit, ParamId::Effect(EffectParam::Param2), unit(raw, 127)),
        CC_BPM => emit_param(
            emit,
            ParamId::Layer(LayerParam::Bpm),
            f32::from(raw.clamp(MIN_BPM.into(), MAX_BPM.into())),
        ),
        CC_CLOCK_DIVIDE => emit_param(
            emit,
            ParamId::Layer(LayerParam::ClockDivide),
            f32::from(raw.min(12)),
        ),
        CC_EFFECT_ENABLED => emit_param(
            emit,
            ParamId::Effect(EffectParam::Enabled),
            f32::from(raw >= 64),
        ),
        CC_EFFECT_MIX => emit_param(emit, ParamId::Effect(EffectParam::Mix), unit(raw, 127)),
        CC_LAYER_MODE => {
            let Some(mode) = layer_mode_from_raw(raw.min(2) as u8) else {
                return false;
            };
            emit(MappedUpdate::LayerMode(mode));
        }
        CC_SPLIT_POINT => emit(MappedUpdate::SplitPoint(
            raw.min(u16::from(MAX_SPLIT_POINT)) as u8,
        )),
        CC_OSC1_FREQUENCY => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
            f32::from(raw.min(120)),
        ),
        CC_OSC1_FINE_TUNE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune),
            ranged(raw, 127, -50.0, 50.0),
        ),
        CC_OSC1_SHAPE => emit_osc_shape(
            emit,
            true,
            F32(ranged(raw, 127, 0.0, 4.0)).round().as_f32() as u16,
        ),
        CC_OSC1_GLIDE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
            unit(raw, 127),
        ),
        CC_OSC2_FREQUENCY => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
            f32::from(raw.min(120)),
        ),
        CC_OSC2_FINE_TUNE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune),
            ranged(raw, 127, -50.0, 50.0),
        ),
        CC_OSC2_SHAPE => emit_osc_shape(
            emit,
            false,
            F32(ranged(raw, 127, 0.0, 4.0)).round().as_f32() as u16,
        ),
        CC_OSC2_GLIDE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
            unit(raw, 127),
        ),
        CC_OSC_MIX => emit_param(emit, ParamId::hesper(HesperParam::Mix), unit(raw, 127)),
        CC_NOISE_LEVEL => emit_param(
            emit,
            ParamId::hesper(HesperParam::NoiseLevel),
            unit(raw, 127),
        ),
        CC_OSC1_SHAPE_MOD => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
            unit(raw, 127),
        ),
        CC_OSC2_SHAPE_MOD => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape),
            unit(raw, 127),
        ),
        CC_GLIDE_ENABLED => emit_param(
            emit,
            ParamId::Voice(VoiceParam::GlideEnabled),
            f32::from(raw >= 64),
        ),
        CC_FILTER_RESONANCE | CC_FILTER_RESONANCE_ALT => emit_param(
            emit,
            ParamId::Filter(FilterParam::Resonance),
            unit(raw, 127),
        ),
        CC_FILTER_CUTOFF | CC_FILTER_CUTOFF_ALT => emit_param(
            emit,
            ParamId::Filter(FilterParam::Cutoff),
            cutoff_raw_to_hz(raw.min(127)),
        ),
        CC_AMP_EG_SUSTAIN => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            unit(raw, 127),
        ),
        CC_AMP_EG_RELEASE => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            release_seconds(raw),
        ),
        CC_AUX_EG_SUSTAIN => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Sustain),
            unit(raw, 127),
        ),
        CC_AUX_EG_RELEASE => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Release),
            release_seconds(raw),
        ),
        CC_AUX_EG_DESTINATION => emit_param(
            emit,
            ParamId::AuxEnv(AuxEnvParam::Destination),
            F32(ranged(raw, 127, 0.0, 52.0)).round().as_f32(),
        ),
        CC_AUX_EG_AMOUNT => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Amount),
            bipolar(raw, 127),
        ),
        CC_AUX_EG_VELOCITY => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Velocity),
            unit(raw, 127),
        ),
        CC_AUX_EG_DELAY => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        ),
        CC_AUX_EG_ATTACK => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Attack),
            attack_decay_seconds(raw),
        ),
        CC_AUX_EG_DECAY => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Decay),
            attack_decay_seconds(raw),
        ),
        CC_FILTER_KEY_TRACK => emit_param(
            emit,
            ParamId::Filter(FilterParam::KeyTrack),
            key_track_from_raw(raw),
        ),
        CC_FILTER_AUDIO_MOD => {
            emit_param(emit, ParamId::Filter(FilterParam::AudioMod), unit(raw, 127))
        }
        CC_FILTER_ENV_AMOUNT => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            bipolar(raw, 127),
        ),
        CC_FILTER_VELOCITY => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Velocity),
            unit(raw, 127),
        ),
        CC_FILTER_EG_DELAY => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        ),
        CC_FILTER_EG_ATTACK => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Attack),
            attack_decay_seconds(raw),
        ),
        CC_FILTER_EG_DECAY => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Decay),
            attack_decay_seconds(raw),
        ),
        CC_FILTER_EG_SUSTAIN => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Sustain),
            unit(raw, 127),
        ),
        CC_FILTER_EG_RELEASE => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Release),
            release_seconds(raw),
        ),
        CC_PAN_SPREAD => emit_param(emit, ParamId::Amp(AmpParam::PanSpread), unit(raw, 127)),
        CC_VCA_INITIAL_LEVEL => emit_param(emit, ParamId::Amp(AmpParam::Level), unit(raw, 127)),
        CC_AMP_ENV_AMOUNT => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            unit(raw, 127),
        ),
        CC_AMP_VELOCITY => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            unit(raw, 127),
        ),
        CC_AMP_EG_DELAY => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        ),
        CC_AMP_EG_ATTACK => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            attack_decay_seconds(raw),
        ),
        CC_AMP_EG_DECAY => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            attack_decay_seconds(raw),
        ),
        CC_ARP_ENABLED => emit_param(emit, ParamId::Arp(ArpParam::Enabled), f32::from(raw >= 64)),
        CC_ARP_MODE => emit_arp_mode(emit, raw),
        CC_ARP_RANGE => emit_param(emit, ParamId::Arp(ArpParam::Range), f32::from(raw.min(2))),
        CC_ARP_REPEATS => emit_param(emit, ParamId::Arp(ArpParam::Repeats), f32::from(raw.min(2))),
        _ => return false,
    }
    true
}

pub(super) fn map_nrpn_with_lfo(
    number: u16,
    raw: u16,
    state: &mut LfoPairingState,
    emit: &mut impl FnMut(MappedUpdate),
) {
    if number == NRPN_MIDI_CLOCK {
        emit(MappedUpdate::MidiClockMode(MidiClockMode::from_index(
            raw as usize,
        )));
        return;
    }
    if (NRPN_LFO1_RATE..=NRPN_LFO4_CLOCK_SYNC).contains(&number) {
        let lfo = usize::from((number - NRPN_LFO1_RATE) / 5);
        match (number - NRPN_LFO1_RATE) % 5 {
            0 => {
                state.lfo_rate_raw[lfo] = Some(raw);
                emit_rev2_lfo_rate(lfo, raw, state.lfo_clock_sync[lfo], emit);
                return;
            }
            4 => {
                let synced = raw != 0;
                state.lfo_clock_sync[lfo] = synced;
                emit_param(emit, lfo_clock_sync_param(lfo), f32::from(synced));
                if let Some(rate_raw) = state.lfo_rate_raw[lfo] {
                    emit_rev2_lfo_rate(lfo, rate_raw, synced, emit);
                }
                return;
            }
            _ => {}
        }
    }
    map_nrpn(number, raw, emit);
}

fn emit_rev2_lfo_rate(lfo: usize, raw: u16, synced: bool, emit: &mut impl FnMut(MappedUpdate)) {
    const RATE: [ParamId; 4] = [
        ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
        ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate),
        ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate),
        ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Rate),
    ];
    const SYNC_DIVISION: [ParamId; 4] = [
        ParamId::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision),
        ParamId::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision),
        ParamId::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision),
        ParamId::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision),
    ];
    if synced {
        emit_param(
            emit,
            SYNC_DIVISION[lfo],
            LfoSyncDivision::from_rev2_raw(raw).index() as f32,
        );
    } else {
        emit_param(
            emit,
            RATE[lfo],
            logarithmic(raw, 150, MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ),
        );
    }
}

const fn lfo_clock_sync_param(lfo: usize) -> ParamId {
    match lfo {
        1 => ParamId::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync),
        2 => ParamId::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync),
        3 => ParamId::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync),
        _ => ParamId::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync),
    }
}

pub(super) fn map_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MappedUpdate)) {
    match number {
        NRPN_OSC1_FREQUENCY => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
            f32::from(raw.min(120)),
        ),
        NRPN_OSC1_FINE_TUNE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune),
            f32::from(raw.min(100)) - 50.0,
        ),
        NRPN_OSC1_SHAPE => emit_osc_shape(emit, true, raw.min(4)),
        NRPN_OSC1_GLIDE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
            unit(raw, 127),
        ),
        NRPN_OSC1_KEYBOARD => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::KeyTrack),
            f32::from(raw != 0),
        ),
        NRPN_OSC2_FREQUENCY => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
            f32::from(raw.min(120)),
        ),
        NRPN_OSC2_FINE_TUNE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune),
            f32::from(raw.min(100)) - 50.0,
        ),
        NRPN_OSC2_SHAPE => emit_osc_shape(emit, false, raw.min(4)),
        NRPN_OSC2_GLIDE => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
            unit(raw, 127),
        ),
        NRPN_OSC2_KEYBOARD => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::KeyTrack),
            f32::from(raw != 0),
        ),
        NRPN_HARD_SYNC => emit_param(
            emit,
            ParamId::hesper(HesperParam::HardSync),
            f32::from(raw != 0),
        ),
        NRPN_GLIDE_MODE => emit_param(
            emit,
            ParamId::Voice(VoiceParam::GlideMode),
            f32::from(raw.min(3)),
        ),
        NRPN_OSC_SLOP => emit_param(emit, ParamId::hesper(HesperParam::Slop), unit(raw, 127)),
        NRPN_OSC_MIX => emit_param(emit, ParamId::hesper(HesperParam::Mix), unit(raw, 127)),
        NRPN_NOISE_LEVEL => emit_param(
            emit,
            ParamId::hesper(HesperParam::NoiseLevel),
            unit(raw, 127),
        ),
        NRPN_FILTER_CUTOFF => emit_param(
            emit,
            ParamId::Filter(FilterParam::Cutoff),
            cutoff_raw_to_hz(raw.min(FILTER_CUTOFF_RAW_MAX)),
        ),
        NRPN_FILTER_RESONANCE => emit_param(
            emit,
            ParamId::Filter(FilterParam::Resonance),
            unit(raw, 127),
        ),
        NRPN_FILTER_KEY_TRACK => emit_param(
            emit,
            ParamId::Filter(FilterParam::KeyTrack),
            key_track_from_raw(raw),
        ),
        NRPN_FILTER_AUDIO_MOD => {
            emit_param(emit, ParamId::Filter(FilterParam::AudioMod), unit(raw, 127))
        }
        NRPN_FILTER_POLES => emit_param(
            emit,
            ParamId::Filter(FilterParam::Poles),
            f32::from(raw != 0),
        ),
        NRPN_FILTER_ENV_AMOUNT => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            bipolar(raw, 254),
        ),
        NRPN_FILTER_VELOCITY => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Velocity),
            unit(raw, 127),
        ),
        NRPN_FILTER_EG_DELAY => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        ),
        NRPN_FILTER_EG_ATTACK => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Attack),
            attack_decay_seconds(raw),
        ),
        NRPN_FILTER_EG_DECAY => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Decay),
            attack_decay_seconds(raw),
        ),
        NRPN_FILTER_EG_SUSTAIN => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Sustain),
            unit(raw, 127),
        ),
        NRPN_FILTER_EG_RELEASE => emit_param(
            emit,
            ParamId::Env(EnvId::Filter, EnvParam::Release),
            release_seconds(raw),
        ),
        NRPN_PAN_SPREAD => emit_param(emit, ParamId::Amp(AmpParam::PanSpread), unit(raw, 127)),
        NRPN_VCA_INITIAL_LEVEL => emit_param(emit, ParamId::Amp(AmpParam::Level), unit(raw, 127)),
        NRPN_PAN_MOD_MODE => emit_param(
            emit,
            ParamId::Amp(AmpParam::PanModMode),
            f32::from(raw != 0),
        ),
        NRPN_PROGRAM_VOLUME => emit_param(
            emit,
            ParamId::Layer(LayerParam::ProgramVolume),
            unit(raw, 127),
        ),
        NRPN_AMP_ENV_AMOUNT => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            unit(raw, 127),
        ),
        NRPN_AMP_VELOCITY => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            unit(raw, 127),
        ),
        NRPN_AMP_EG_DELAY => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        ),
        NRPN_AMP_EG_ATTACK => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            attack_decay_seconds(raw),
        ),
        NRPN_AMP_EG_DECAY => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            attack_decay_seconds(raw),
        ),
        NRPN_AMP_EG_SUSTAIN => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            unit(raw, 127),
        ),
        NRPN_AMP_EG_RELEASE => emit_param(
            emit,
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            release_seconds(raw),
        ),
        NRPN_LFO1_RATE..=NRPN_LFO4_CLOCK_SYNC => map_lfo_nrpn(number, raw, emit),
        NRPN_AUX_EG_DESTINATION => emit_param(
            emit,
            ParamId::AuxEnv(AuxEnvParam::Destination),
            f32::from(ModDestination::from_index(usize::from(raw.min(52))).index() as u16),
        ),
        NRPN_AUX_EG_AMOUNT => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Amount),
            bipolar(raw, 254),
        ),
        NRPN_AUX_EG_VELOCITY => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Velocity),
            unit(raw, 127),
        ),
        NRPN_AUX_EG_DELAY => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Delay),
            ranged(raw, 127, 0.0, 5.0),
        ),
        NRPN_AUX_EG_ATTACK => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Attack),
            attack_decay_seconds(raw),
        ),
        NRPN_AUX_EG_DECAY => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Decay),
            attack_decay_seconds(raw),
        ),
        NRPN_AUX_EG_SUSTAIN => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Sustain),
            unit(raw, 127),
        ),
        NRPN_AUX_EG_RELEASE => emit_param(
            emit,
            ParamId::Env(EnvId::Aux, EnvParam::Release),
            release_seconds(raw),
        ),
        NRPN_FREE_MOD_START..=NRPN_FREE_MOD_END => map_free_mod_nrpn(number, raw, emit),
        NRPN_AUX_EG_LOOP => emit_param(
            emit,
            ParamId::AuxEnv(AuxEnvParam::Loop),
            f32::from(raw != 0),
        ),
        NRPN_OSC1_NOTE_RESET => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset),
            f32::from(raw != 0),
        ),
        NRPN_PITCH_BEND_RANGE => emit_param(
            emit,
            ParamId::Voice(VoiceParam::PitchBendRange),
            f32::from(raw.min(12)),
        ),
        NRPN_OSC1_SHAPE_MOD => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
            shape_mod_from_raw(raw),
        ),
        NRPN_OSC2_SHAPE_MOD => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape),
            shape_mod_from_raw(raw),
        ),
        NRPN_OSC2_NOTE_RESET => emit_param(
            emit,
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::NoteReset),
            f32::from(raw != 0),
        ),
        NRPN_LFO1_KEY_SYNC => emit_param(
            emit,
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
            f32::from(raw != 0),
        ),
        NRPN_LFO2_KEY_SYNC => emit_param(
            emit,
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::KeySync),
            f32::from(raw != 0),
        ),
        NRPN_LFO3_KEY_SYNC => emit_param(
            emit,
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::KeySync),
            f32::from(raw != 0),
        ),
        NRPN_LFO4_KEY_SYNC => emit_param(
            emit,
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::KeySync),
            f32::from(raw != 0),
        ),
        NRPN_SUB_OSC_LEVEL => {
            emit_param(emit, ParamId::hesper(HesperParam::SubLevel), unit(raw, 127))
        }
        NRPN_GLIDE_ENABLED => emit_param(
            emit,
            ParamId::Voice(VoiceParam::GlideEnabled),
            f32::from(raw != 0),
        ),
        NRPN_DEDICATED_MOD_START..=NRPN_DEDICATED_MOD_END => {
            map_dedicated_mod_nrpn(number, raw, emit)
        }
        NRPN_EFFECT_ENABLED => emit_param(
            emit,
            ParamId::Effect(EffectParam::Enabled),
            f32::from(raw != 0),
        ),
        NRPN_EFFECT_TYPE => emit_effect_type(emit, raw),
        NRPN_EFFECT_MIX => emit_param(emit, ParamId::Effect(EffectParam::Mix), unit(raw, 127)),
        NRPN_EFFECT_PARAM1 => {
            emit_param(emit, ParamId::Effect(EffectParam::Param1), unit(raw, 255))
        }
        NRPN_EFFECT_PARAM2 => {
            emit_param(emit, ParamId::Effect(EffectParam::Param2), unit(raw, 127))
        }
        NRPN_EFFECT_CLOCK_SYNC => emit_param(
            emit,
            ParamId::Effect(EffectParam::ClockSync),
            f32::from(raw != 0),
        ),
        NRPN_LAYER_MODE => {
            if let Some(mode) = layer_mode_from_raw(raw.min(2) as u8) {
                emit(MappedUpdate::LayerMode(mode));
            }
        }
        NRPN_UNISON_DETUNE => emit_param(
            emit,
            ParamId::Voice(VoiceParam::UnisonDetune),
            f32::from(raw.min(16)),
        ),
        NRPN_UNISON_ENABLED => emit_param(
            emit,
            ParamId::Voice(VoiceParam::UnisonEnabled),
            f32::from(raw != 0),
        ),
        NRPN_UNISON_MODE => emit_param(
            emit,
            ParamId::Voice(VoiceParam::UnisonMode),
            f32::from(raw.min(16)),
        ),
        NRPN_KEY_MODE => emit_param(
            emit,
            ParamId::Voice(VoiceParam::KeyMode),
            key_mode_index(raw),
        ),
        NRPN_SPLIT_POINT => emit(MappedUpdate::SplitPoint(
            raw.min(u16::from(MAX_SPLIT_POINT)) as u8,
        )),
        NRPN_CLOCK_DIVIDE => emit_param(
            emit,
            ParamId::Layer(LayerParam::ClockDivide),
            f32::from(raw.min(12)),
        ),
        NRPN_BPM => emit_param(
            emit,
            ParamId::Layer(LayerParam::Bpm),
            f32::from(raw.clamp(MIN_BPM.into(), MAX_BPM.into())),
        ),
        NRPN_SEQUENCER_RUNNING => emit(MappedUpdate::SequencerRunning(raw != 0)),
        NRPN_SEQUENCER_RECORDING => emit(MappedUpdate::SequencerRecording(raw != 0)),
        NRPN_ARP_ENABLED => emit_param(emit, ParamId::Arp(ArpParam::Enabled), f32::from(raw != 0)),
        NRPN_ARP_MODE => emit_arp_mode(emit, raw),
        NRPN_ARP_RANGE => emit_param(emit, ParamId::Arp(ArpParam::Range), f32::from(raw.min(2))),
        NRPN_ARP_REPEATS => {
            emit_param(emit, ParamId::Arp(ArpParam::Repeats), f32::from(raw.min(2)))
        }
        NRPN_ARP_RELATCH => emit_param(emit, ParamId::Arp(ArpParam::Relatch), f32::from(raw != 0)),
        NRPN_GATED_MODE => emit(MappedUpdate::Sequence(SequenceUpdate::GatedMode(
            GatedSequencerMode::from_index(usize::from(raw.min(4))),
        ))),
        NRPN_SEQUENCER_TYPE => emit(MappedUpdate::Sequence(SequenceUpdate::Type(if raw == 0 {
            SequencerType::Polyphonic
        } else {
            SequencerType::Gated
        }))),
        NRPN_GATED_DESTINATION_START..=NRPN_GATED_DESTINATION_END => {
            emit(MappedUpdate::Sequence(SequenceUpdate::GatedDestination {
                track: (number - NRPN_GATED_DESTINATION_START) as u8,
                destination: GatedDestination::from_rev2_raw(raw),
            }))
        }
        NRPN_GATED_STEP_START..=NRPN_GATED_STEP_END => {
            emit(MappedUpdate::Sequence(SequenceUpdate::GatedStep {
                track: ((number - NRPN_GATED_STEP_START) / GATED_STEP_COUNT as u16) as u8,
                step: ((number - NRPN_GATED_STEP_START) % GATED_STEP_COUNT as u16) as u8,
                value: GatedStep::from_rev2_raw(raw),
            }))
        }
        NRPN_POLY_NOTE_START..=NRPN_POLY_END => {
            let field = number - NRPN_POLY_NOTE_START;
            let lane = field / POLY_LANE_NRPN_STRIDE;
            let in_lane = field % POLY_LANE_NRPN_STRIDE;
            let step = in_lane % POLY_STEP_COUNT as u16;
            if in_lane < POLY_VELOCITY_NRPN_OFFSET {
                emit(MappedUpdate::Sequence(SequenceUpdate::PolyNote {
                    step: step as u8,
                    lane: lane as u8,
                    value: PolyNote::from_rev2_raw(raw),
                }));
            } else {
                emit(MappedUpdate::Sequence(SequenceUpdate::PolyVelocity {
                    step: step as u8,
                    lane: lane as u8,
                    value: PolyVelocity::from_rev2_raw(raw),
                }));
            }
        }
        NRPN_MIDI_CLOCK => emit(MappedUpdate::MidiClockMode(MidiClockMode::from_index(
            raw as usize,
        ))),
        _ => {}
    }
}

fn emit_effect_type(emit: &mut impl FnMut(MappedUpdate), raw: u16) {
    match EffectType::from_rev2_raw(raw) {
        Some(effect) => emit_param(
            emit,
            ParamId::Effect(EffectParam::Type),
            effect.index() as f32,
        ),
        None => emit_param(emit, ParamId::Effect(EffectParam::Enabled), 0.0),
    }
}

/// The Rev2 lists Random before Assign, unlike [`ArpMode::index`], which keeps
/// the Prophet '08 order that stored patches use.
fn arp_mode_from_raw(raw: u16) -> ArpMode {
    match raw {
        1 => ArpMode::Down,
        2 => ArpMode::UpDown,
        3 => ArpMode::Random,
        _ if raw >= 4 => ArpMode::Assign,
        _ => ArpMode::Up,
    }
}

pub(super) fn arp_mode_raw(mode: ArpMode) -> u16 {
    match mode {
        ArpMode::Up => 0,
        ArpMode::Down => 1,
        ArpMode::UpDown => 2,
        ArpMode::Random => 3,
        ArpMode::Assign => 4,
    }
}

fn emit_arp_mode(emit: &mut impl FnMut(MappedUpdate), raw: u16) {
    let mode = arp_mode_from_raw(raw);
    emit_param(emit, ParamId::Arp(ArpParam::Mode), mode.index() as f32);
}

fn map_lfo_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MappedUpdate)) {
    let lfo = usize::from((number - NRPN_LFO1_RATE) / 5);
    let field = (number - NRPN_LFO1_RATE) % 5;
    let params = [
        [
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync),
        ],
        [
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync),
        ],
        [
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync),
        ],
        [
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Rate),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Waveform),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Depth),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Destination),
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync),
        ],
    ];
    let value = match field {
        0 => logarithmic(raw, 150, MIN_LFO_RATE_HZ, MAX_LFO_RATE_HZ),
        1 => f32::from(raw.min(4)),
        2 => unit(raw, 127),
        NRPN_OSC1_GLIDE => {
            f32::from(ModDestination::from_index(usize::from(raw.min(52))).index() as u16)
        }
        _ => f32::from(raw != 0),
    };
    emit_param(emit, params[lfo][field as usize], value);
}

fn map_free_mod_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MappedUpdate)) {
    let index = usize::from((number - NRPN_FREE_MOD_START) / 3);
    let parameter = match (number - NRPN_FREE_MOD_START) % 3 {
        0 => ModulationParam::Source(ModSource::from_index(usize::from(raw.min(22)))),
        1 => ModulationParam::Amount(bipolar(raw, 254)),
        _ => ModulationParam::Destination(ModDestination::from_index(usize::from(raw.min(52)))),
    };
    emit(MappedUpdate::Modulation {
        route: ModRoute::Free(index),
        parameter,
    });
}

fn map_dedicated_mod_nrpn(number: u16, raw: u16, emit: &mut impl FnMut(MappedUpdate)) {
    let index = usize::from((number - NRPN_DEDICATED_MOD_START) / 2);
    let parameter = if (number - NRPN_DEDICATED_MOD_START).is_multiple_of(2) {
        ModulationParam::Amount(bipolar(raw, 254))
    } else {
        ModulationParam::Destination(ModDestination::from_index(usize::from(raw.min(52))))
    };
    emit(MappedUpdate::Modulation {
        route: ModRoute::Dedicated(DedicatedModSource::ALL[index]),
        parameter,
    });
}

pub(super) fn nrpn_max(number: u16) -> Option<u16> {
    if (NRPN_POLY_NOTE_START..=NRPN_POLY_END).contains(&number) {
        return Some(
            if (number - NRPN_POLY_NOTE_START) % POLY_LANE_NRPN_STRIDE < POLY_VELOCITY_NRPN_OFFSET {
                NRPN_RADIX
            } else {
                255
            },
        );
    }
    Some(match number {
        NRPN_OSC1_FREQUENCY | NRPN_OSC2_FREQUENCY => 120,
        NRPN_OSC1_FINE_TUNE | NRPN_OSC2_FINE_TUNE => 100,
        NRPN_OSC1_SHAPE | 7 | 38 | 43 | 48 | 53 => 4,
        NRPN_HARD_SYNC
        | 19
        | 41
        | 46
        | 51
        | 56
        | 97
        | 99
        | 104..=108
        | 153
        | NRPN_EFFECT_CLOCK_SYNC => 1,
        NRPN_GLIDE_MODE => 3,
        NRPN_GLIDE_ENABLED | NRPN_UNISON_ENABLED => 1,
        NRPN_LAYER_MODE => 2,
        NRPN_UNISON_DETUNE | NRPN_UNISON_MODE => 16,
        NRPN_KEY_MODE => 5,
        NRPN_SPLIT_POINT => 120,
        NRPN_CLOCK_DIVIDE => 12,
        NRPN_BPM => u16::from(MAX_BPM),
        NRPN_SEQUENCER_RUNNING | NRPN_SEQUENCER_RECORDING => 1,
        NRPN_GATED_MODE => 4,
        NRPN_SEQUENCER_TYPE => 1,
        NRPN_GATED_DESTINATION_START | 186 => 52,
        185 | 187 => 53,
        NRPN_GATED_STEP_START..=NRPN_GATED_STEP_END => 127,
        NRPN_ARP_ENABLED => 1,
        NRPN_ARP_MODE => 4,
        NRPN_ARP_RANGE => 2,
        NRPN_ARP_REPEATS => 2,
        NRPN_ARP_RELATCH => 1,
        NRPN_MIDI_CLOCK => 4,
        NRPN_EDIT_LAYER => 1,
        NRPN_FILTER_CUTOFF => 164,
        NRPN_FILTER_ENV_AMOUNT
        | 58
        | 66
        | 69
        | 72
        | 75
        | 78
        | 81
        | 84
        | 87
        | 116
        | 118
        | 120
        | 122
        | 124 => 254,
        37 | 42 | 47 | 52 => 150,
        40 | 45 | 50 | 55 | 57 | 67 | 70 | 73 | 76 | 79 | 82 | 85 | 88 | 117 | 119 | 121 | 123
        | 125 => 52,
        65 | 68 | 71 | 74 | 77 | 80 | 83 | 86 => 22,
        NRPN_OSC1_SHAPE_MOD | NRPN_OSC2_SHAPE_MOD => 99,
        NRPN_PITCH_BEND_RANGE => 12,
        NRPN_EFFECT_TYPE => 13,
        NRPN_VCA_INITIAL_LEVEL => 127,
        NRPN_PAN_MOD_MODE => 1,
        NRPN_EFFECT_PARAM1 => 255,
        12..=14
        | 16..=18
        | 21..=26
        | 28..=36
        | 39
        | 44
        | 49
        | 54
        | 59..=64
        | 110
        | 155
        | NRPN_EFFECT_PARAM2 => 127,
        _ => return None,
    })
}
