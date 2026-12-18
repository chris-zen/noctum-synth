#![cfg(all(
    feature = "wide-4",
    feature = "filter-all",
    not(feature = "fast-math"),
    not(feature = "oscillator-polyblep")
))]

use synth_core::VOICE_PACKS;
use synth_prophet::rev2::{
    AmpParam, AuxEnvParam, ControlMessage, EnvId, EnvParam, FilterParam, LayerTarget, LfoParam,
    LfoSlot, ModDestination, ModRoute, ModSource, OscParam, OscSlot, ParamId, Rev2Param,
    SynthEngine, VoiceParam,
};

type Engine = SynthEngine<VOICE_PACKS, 4096>;

struct Scenario {
    params: &'static [(ParamId, f32)],
    routes: &'static [(ModSource, ModDestination, f32)],
    lfo_destinations: &'static [(ParamId, ModDestination)],
}

fn render(scenario: &Scenario, divisor: u32) -> Vec<f32> {
    let mut engine = Engine::new(48_000.0);
    engine.set_control_divisor(divisor);
    for &(param, value) in scenario.params {
        engine.handle_control(ControlMessage::edit_param(param, value));
    }
    for &(param, destination) in scenario.lfo_destinations {
        engine.handle_control(ControlMessage::edit_param(
            param,
            destination.index() as f32,
        ));
    }
    for (index, &(source, destination, amount)) in scenario.routes.iter().enumerate() {
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            route: ModRoute::Free(index),
            enabled: true,
            source,
            destination,
            amount,
        });
    }

    let mut rendered = Vec::new();
    let mut render_frames = |engine: &mut Engine, frames: usize| {
        let start = rendered.len();
        rendered.resize(start + frames * 2, 0.0);
        engine.process(&mut rendered[start..]);
    };

    // Apply the configured controls before the first note event.
    engine.process(&mut vec![0.0; divisor as usize * 2]);
    engine.note_on(48, 0.82);
    render_frames(&mut engine, 1500);
    engine.note_on(55, 0.55);
    engine.note_on(64, 0.9);
    render_frames(&mut engine, 1500);
    engine.note_off(48);
    render_frames(&mut engine, 1500);
    engine.all_notes_off();
    render_frames(&mut engine, 3000);
    rendered
}

fn digest(samples: &[f32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for sample in samples {
        for byte in sample.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

const BASE: &[(ParamId, f32)] = &[
    (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Enabled), 1.0),
    (ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 1.0),
    (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform), 0.0),
    (ParamId::rev2_osc(OscSlot::Osc2, OscParam::Waveform), 3.0),
    (ParamId::rev2_osc(OscSlot::Osc2, OscParam::FineTune), 6.0),
    (ParamId::rev2(Rev2Param::Mix), 0.4),
    (ParamId::rev2(Rev2Param::SubLevel), 0.2),
    (ParamId::rev2(Rev2Param::NoiseLevel), 0.05),
    (ParamId::Filter(FilterParam::Cutoff), 1_800.0),
    (ParamId::Filter(FilterParam::Resonance), 0.35),
    (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.01),
    (ParamId::Env(EnvId::Amp, EnvParam::Decay), 0.2),
    (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.6),
    (ParamId::Env(EnvId::Amp, EnvParam::Release), 0.15),
];

macro_rules! params {
    ($($extra:expr),* $(,)?) => {{
        const EXTRA: &[(ParamId, f32)] = &[$($extra),*];
        const ALL: [(ParamId, f32); BASE.len() + EXTRA.len()] = {
            let mut all = [(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Enabled), 0.0); BASE.len() + EXTRA.len()];
            let mut index = 0;
            while index < BASE.len() {
                all[index] = BASE[index];
                index += 1;
            }
            let mut extra = 0;
            while extra < EXTRA.len() {
                all[index + extra] = EXTRA[extra];
                extra += 1;
            }
            all
        };
        &ALL as &'static [(ParamId, f32)]
    }};
}

fn scenarios() -> Vec<(&'static str, Scenario)> {
    vec![
        (
            "filter envelope, key track and velocity",
            Scenario {
                params: params![
                    (ParamId::Env(EnvId::Filter, EnvParam::Amount), 0.7),
                    (ParamId::Env(EnvId::Filter, EnvParam::Velocity), 0.4),
                    (ParamId::Filter(FilterParam::KeyTrack), 1.0),
                    (ParamId::Env(EnvId::Filter, EnvParam::Attack), 0.02),
                    (ParamId::Env(EnvId::Filter, EnvParam::Decay), 0.3),
                    (ParamId::Env(EnvId::Filter, EnvParam::Sustain), 0.3),
                ],
                routes: &[],
                lfo_destinations: &[],
            },
        ),
        (
            "audio mod and resonance",
            Scenario {
                params: params![
                    (ParamId::Filter(FilterParam::AudioMod), 0.45),
                    (ParamId::Filter(FilterParam::Resonance), 0.8),
                ],
                routes: &[],
                lfo_destinations: &[],
            },
        ),
        (
            "lfo to cutoff single route",
            Scenario {
                params: params![
                    (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.5),
                    (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.5)
                ],
                routes: &[],
                lfo_destinations: &[(
                    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                    ModDestination::FilterCutoff,
                )],
            },
        ),
        (
            "lfo to pwm and pitch",
            Scenario {
                params: params![
                    (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 3.0),
                    (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.4),
                    (ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate), 6.5),
                    (ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Depth), 0.2),
                    (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform), 3.0),
                ],
                routes: &[],
                lfo_destinations: &[
                    (
                        ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                        ModDestination::Osc1ShapeMod,
                    ),
                    (
                        ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
                        ModDestination::OscAllFrequency,
                    ),
                ],
            },
        ),
        (
            "matrix routes to vca pan resonance and cutoff",
            Scenario {
                params: params![
                    (ParamId::Amp(AmpParam::PanSpread), 0.6),
                    (ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate), 2.0),
                    (ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Depth), 0.7),
                    (ParamId::Env(EnvId::Amp, EnvParam::Velocity), 0.5),
                ],
                routes: &[
                    (ModSource::Lfo3, ModDestination::Pan, 0.5),
                    (ModSource::Velocity, ModDestination::FilterCutoff, 0.3),
                    (ModSource::Lfo3, ModDestination::FilterResonance, 0.2),
                    (ModSource::Lfo3, ModDestination::Vca, 0.2),
                ],
                lfo_destinations: &[],
            },
        ),
        (
            "aux envelope to pitch and filter env time",
            Scenario {
                params: params![
                    (ParamId::Env(EnvId::Aux, EnvParam::Amount), 0.5),
                    (ParamId::Env(EnvId::Aux, EnvParam::Attack), 0.05),
                    (ParamId::Env(EnvId::Aux, EnvParam::Decay), 0.3),
                    (ParamId::Env(EnvId::Aux, EnvParam::Sustain), 0.2),
                    (ParamId::Env(EnvId::Filter, EnvParam::Amount), 0.5),
                ],
                routes: &[(ModSource::Dc, ModDestination::Env3Attack, 0.4)],
                lfo_destinations: &[(
                    ParamId::AuxEnv(AuxEnvParam::Destination),
                    ModDestination::Osc2Frequency,
                )],
            },
        ),
        (
            "glide with key track and vca bias",
            Scenario {
                params: params![
                    (ParamId::Voice(VoiceParam::GlideEnabled), 1.0),
                    (ParamId::Voice(VoiceParam::GlideMode), 0.0),
                    (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Glide), 60.0),
                    (ParamId::rev2_osc(OscSlot::Osc2, OscParam::Glide), 60.0),
                    (ParamId::Filter(FilterParam::KeyTrack), 1.0),
                    (ParamId::Amp(AmpParam::Level), 0.1),
                ],
                routes: &[],
                lfo_destinations: &[],
            },
        ),
    ]
}

// Captured after applying setup controls before the first note. Five cases
// match the previous implementation bit-for-bit. Pitch-modulated note changes
// now resolve final pitch once, eliminating the old intermediate unmodulated
// correction transition (verified against the previous renderer: maximum
// differences 5.98e-5 for LFO pitch/PWM and 2.27e-4 for auxiliary pitch).
// Re-baselined when white-noise seeds became a function of the global voice index
// (voice migration, M2.3): with `NoiseLevel` at 0 all seven digests equal the
// previous ones, so only the noise stream changed. Unchanged by the move to eight
// voices per block (M2.7): these scenarios sound one voice, so no sum changes.
// "audio mod and resonance" re-baselined when the Distributed Newton filter moved
// to one feedback law across its self-oscillation threshold (resonance 0.8).
// All re-baselined when the desktop default filter became the Analog OTA Cascade
// and oversampling moved to the half-band resampler.
const DIVISOR_ONE_DIGESTS: [u64; 7] = [
    0xfff20cd44856e6fd,
    0x4535b7717674a4e5,
    0x557b7228dc399c35,
    0x9aa9cdcf3020d6a1,
    0x8dc7ea0edee12bb2,
    0xac06dfde034fd6c5,
    0x2fba8349af30ee35,
];

/// Index of the "audio mod and resonance" scenario in `DIVISOR_ONE_DIGESTS`.
const AUDIO_MOD_AND_RESONANCE: usize = 1;

/// What Linux on x86-64 renders for "audio mod and resonance". That scenario runs the
/// filter at resonance 0.8, right at its self-oscillation threshold, where differences in
/// the last bit of the platform's maths (fused multiply-add, libm) grow into a different
/// signal. The other six scenarios match `DIVISOR_ONE_DIGESTS` on every platform.
const LINUX_X86_64_AUDIO_MOD_AND_RESONANCE: u64 = 0x26c6_b028_2952_1f4d;

fn expected_digest(index: usize) -> u64 {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) && index == AUDIO_MOD_AND_RESONANCE {
        LINUX_X86_64_AUDIO_MOD_AND_RESONANCE
    } else {
        DIVISOR_ONE_DIGESTS[index]
    }
}

#[test]
fn divisor_one_renders_match_the_explicit_control_tick_reference() {
    let scenarios = scenarios();
    assert_eq!(
        scenarios[AUDIO_MOD_AND_RESONANCE].0, "audio mod and resonance",
        "the Linux digest override points at the wrong scenario"
    );
    for (index, (name, scenario)) in scenarios.iter().enumerate() {
        let expected = expected_digest(index);
        let samples = render(scenario, 1);
        let peak = samples
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak > 0.01, "{name} rendered silence");
        assert_eq!(
            digest(&samples),
            expected,
            "{name}: {:#018x}",
            digest(&samples)
        );
    }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn divided_control_rates_render_the_same_program_material() {
    for (name, scenario) in scenarios() {
        let reference = rms(&render(&scenario, 1));
        for divisor in [2, 4, 8, 16] {
            let samples = render(&scenario, divisor);
            assert!(
                samples.iter().all(|sample| sample.is_finite()),
                "{name} divisor {divisor} produced a non-finite sample"
            );
            let level = rms(&samples);
            assert!(
                level > reference * 0.7 && level < reference * 1.4,
                "{name} divisor {divisor}: rms {level} vs {reference}"
            );
        }
    }
}

#[test]
fn control_divisor_survives_engine_reset_and_clamps() {
    let mut engine = Engine::new(48_000.0);
    engine.set_control_divisor(0);
    assert_eq!(engine.control_divisor(), 1);
    engine.set_control_divisor(1_000);
    assert_eq!(engine.control_divisor(), synth_core::MAX_CONTROL_DIVISOR);
    engine.set_control_divisor(4);
    engine.note_on(60, 0.8);
    let mut buffer = vec![0.0f32; 4096];
    engine.process(&mut buffer);
    assert_eq!(engine.control_divisor(), 4);
    assert!(buffer.iter().any(|sample| sample.abs() > 0.001));
}
