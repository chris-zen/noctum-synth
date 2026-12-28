#![cfg(all(
    feature = "wide-4",
    feature = "filter-all",
    not(feature = "fast-math"),
    not(feature = "oscillator-polyblep")
))]

use noctum_core::{ArpMode, VOICE_PACKS};
use noctum_hesper::instrument::{
    ArpParam, ControlMessage, EffectParam, EffectType, EnvId, EnvParam, FilterParam, GlideMode,
    HesperParam, LayerParam, LayerPatch, LayerTarget, LfoParam, LfoSlot, ModDestination,
    ModMatrixSlot, ModRoute, ModSource, OscParam, OscSlot, ParamId, Patch, SynthEngine, UnisonMode,
    VoiceParam,
};

#[test]
fn representative_one_layer_render_is_bit_identical() {
    let mut engine = SynthEngine::<VOICE_PACKS, 4096>::new(48_000.0);
    for (param, value) in [
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform), 2.0),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.37),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune), 7.25),
        (ParamId::hesper(HesperParam::Mix), 0.42),
        (ParamId::Filter(FilterParam::Cutoff), 3_200.0),
        (ParamId::Filter(FilterParam::Resonance), 0.31),
        (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.004),
        (ParamId::Env(EnvId::Amp, EnvParam::Decay), 0.18),
        (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.73),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 4.7),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.24),
        (
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::OscAllFrequency.index() as f32,
        ),
        (ParamId::Voice(VoiceParam::GlideEnabled), 1.0),
        (
            ParamId::Voice(VoiceParam::GlideMode),
            GlideMode::FixedRate.index() as f32,
        ),
        (
            ParamId::Voice(VoiceParam::UnisonMode),
            UnisonMode::V4.index() as f32,
        ),
        (ParamId::Voice(VoiceParam::UnisonDetune), 5.5),
        (ParamId::Voice(VoiceParam::UnisonEnabled), 1.0),
        (ParamId::Effect(EffectParam::Enabled), 1.0),
        (
            ParamId::Effect(EffectParam::Type),
            EffectType::DelayMono.index() as f32,
        ),
        (ParamId::Effect(EffectParam::Mix), 0.36),
        (ParamId::Effect(EffectParam::Param1), 0.08),
        (ParamId::Effect(EffectParam::Param2), 0.41),
        (ParamId::Layer(LayerParam::ProgramVolume), 0.77),
    ] {
        engine.handle_control(ControlMessage::edit_param(param, value));
    }
    engine.handle_control(ControlMessage::SetModulation {
        target: LayerTarget::Edit,
        slot: ModRoute::Free(0).slot(),
        route: ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::FilterCutoff,
            amount: 0.27,
        }
        .into(),
    });
    engine.note_on(48, 0.82);

    let mut rendered = vec![0.0; 2048 * 2];
    engine.process(&mut rendered);
    engine.note_on(55, 0.63);
    engine.sustain_pedal(true);
    engine.note_off(48);
    let start = rendered.len();
    rendered.resize(start + 2048 * 2, 0.0);
    engine.process(&mut rendered[start..]);

    let mut patch = LayerPatch::default();
    patch.osc1.fine_tune = -11.0;
    patch.osc2.fine_tune = 9.0;
    patch.filter.cutoff = 5_400.0;
    patch.filter.resonance = 0.48;
    patch.unison_enabled = true;
    patch.unison_mode = UnisonMode::V4;
    patch.unison_detune = 3.25;
    patch.glide_enabled = true;
    patch.glide_mode = GlideMode::FixedTime;
    patch.effects.enabled = true;
    patch.effects.effect_type = EffectType::Chorus;
    patch.effects.mix = 0.29;
    patch.effects.param1 = 0.53;
    patch.effects.param2 = 0.22;
    patch.program_volume = 0.68;
    engine.apply_patch(&Patch {
        layer_a: patch,
        ..Patch::default()
    });
    engine.note_off(55);
    engine.sustain_pedal(false);
    engine.note_on(67, 0.91);
    let start = rendered.len();
    rendered.resize(start + 3072 * 2, 0.0);
    engine.process(&mut rendered[start..]);

    engine.all_notes_off();
    engine.handle_control(ControlMessage::edit_param(
        ParamId::Voice(VoiceParam::UnisonEnabled),
        0.0,
    ));
    engine.handle_control(ControlMessage::edit_param(
        ParamId::Arp(ArpParam::Mode),
        ArpMode::UpDown.index() as f32,
    ));
    engine.handle_control(ControlMessage::edit_param(
        ParamId::Arp(ArpParam::Enabled),
        1.0,
    ));
    engine.note_on(60, 0.72);
    engine.note_on(64, 0.76);
    engine.note_on(67, 0.8);
    let start = rendered.len();
    rendered.resize(start + 12_000 * 2, 0.0);
    engine.process(&mut rendered[start..]);

    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for sample in rendered {
        for byte in sample.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    // Re-baselined when the voice block grew from four to eight voices (voice
    // migration, M2.7): the first three segments (14,336 samples) are bit-identical to
    // the previous render; the arpeggio segment differs by at most 9.9e-5 (peak 0.61,
    // RMS of the difference 5.4e-5), because blocks that used to idle now share
    // their per-block parameter smoothers with the sounding voices.
    // Re-baselined again when the desktop default filter became the Analog OTA
    // Cascade and oversampling moved to the half-band resampler.
    // Re-baselined when the effects began smoothing their knobs, fading in on
    // enable and working out their settings once per control tick.
    // Re-baselined when the delays' mix, and later the chorus's, became an
    // equal-power crossfade.
    // Four-voice blocks (the default with `wide-4`) have their own hash: the
    // arpeggio segment differs from the eight-voice render, for the reason given
    // above about per-block parameter smoothers.
    let expected: u64 = if noctum_core::VOICES_PER_BLOCK == 4 {
        0xbb63_a0df_4883_6b1e
    } else {
        0x8675_d596_766f_b185
    };
    assert_eq!(hash, expected);
}
