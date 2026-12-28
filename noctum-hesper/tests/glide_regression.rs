#![cfg(all(
    feature = "wide-4",
    feature = "filter-all",
    not(feature = "fast-math"),
    not(feature = "oscillator-polyblep")
))]

use noctum_core::VOICE_PACKS;
use noctum_hesper::instrument::{
    ControlMessage, EnvId, EnvParam, FilterParam, HesperParam, OscParam, OscSlot, ParamId,
    SourceParam, SynthEngine, VoiceParam,
};

type Engine = SynthEngine<VOICE_PACKS, 4096>;

struct Scenario {
    name: &'static str,
    params: &'static [(ParamId, f32)],
}

const BASE: &[(ParamId, f32)] = &[
    (
        ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Enabled,
        ))),
        1.0,
    ),
    (
        ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Enabled,
        ))),
        1.0,
    ),
    (
        ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Waveform,
        ))),
        0.0,
    ),
    (
        ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Waveform,
        ))),
        0.0,
    ),
    (
        ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::FineTune,
        ))),
        4.0,
    ),
    (ParamId::Source(SourceParam::Hesper(HesperParam::Mix)), 0.5),
    (ParamId::Filter(FilterParam::Cutoff), 1_500.0),
    (ParamId::Filter(FilterParam::Resonance), 0.3),
    (ParamId::Filter(FilterParam::KeyTrack), 1.0),
    (ParamId::Env(EnvId::Filter, EnvParam::Amount), 0.4),
    (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.005),
    (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.8),
    (ParamId::Env(EnvId::Amp, EnvParam::Release), 0.1),
    (ParamId::Voice(VoiceParam::GlideEnabled), 1.0),
];

fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "fixed rate glide on both oscillators",
            params: &[
                (ParamId::Voice(VoiceParam::GlideMode), 0.0),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::Glide,
                    ))),
                    0.55,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::Glide,
                    ))),
                    0.55,
                ),
            ],
        },
        Scenario {
            name: "fixed time glide with different amounts",
            params: &[
                (ParamId::Voice(VoiceParam::GlideMode), 2.0),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::Glide,
                    ))),
                    0.35,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::Glide,
                    ))),
                    0.9,
                ),
            ],
        },
        Scenario {
            name: "auto glide with osc 1 keyboard off",
            params: &[
                (ParamId::Voice(VoiceParam::GlideMode), 1.0),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::Glide,
                    ))),
                    0.7,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::Glide,
                    ))),
                    0.7,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::KeyTrack,
                    ))),
                    0.0,
                ),
            ],
        },
        Scenario {
            name: "osc 2 keyboard off with osc 1 glide only",
            params: &[
                (ParamId::Voice(VoiceParam::GlideMode), 3.0),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::Glide,
                    ))),
                    0.8,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::Glide,
                    ))),
                    0.0,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::KeyTrack,
                    ))),
                    0.0,
                ),
            ],
        },
        Scenario {
            name: "unison detune with glide",
            params: &[
                (ParamId::Voice(VoiceParam::GlideMode), 0.0),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::Glide,
                    ))),
                    0.5,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::Glide,
                    ))),
                    0.5,
                ),
                (ParamId::Voice(VoiceParam::UnisonEnabled), 1.0),
                (ParamId::Voice(VoiceParam::UnisonDetune), 0.6),
            ],
        },
        Scenario {
            name: "last note priority with glide",
            params: &[
                (ParamId::Voice(VoiceParam::GlideMode), 2.0),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc1,
                        OscParam::Glide,
                    ))),
                    0.6,
                ),
                (
                    ParamId::Source(SourceParam::Hesper(HesperParam::Osc(
                        OscSlot::Osc2,
                        OscParam::Glide,
                    ))),
                    0.6,
                ),
                (ParamId::Voice(VoiceParam::KeyMode), 4.0),
            ],
        },
    ]
}

fn render(scenario: &Scenario, divisor: u32) -> Vec<f32> {
    let mut engine = Engine::new(48_000.0);
    engine.set_control_divisor(divisor);
    for &(param, value) in BASE.iter().chain(scenario.params) {
        engine.handle_control(ControlMessage::edit_param(param, value));
    }

    let mut rendered = Vec::new();
    let mut render_frames = |engine: &mut Engine, frames: usize| {
        let start = rendered.len();
        rendered.resize(start + frames * 2, 0.0);
        engine.process(&mut rendered[start..]);
    };

    // Apply setup on a full control interval before note events.
    engine.process(&mut vec![0.0; divisor as usize * 2]);
    engine.note_on(48, 0.8);
    render_frames(&mut engine, 2000);
    engine.note_on(60, 0.7);
    render_frames(&mut engine, 2000);
    engine.note_on(55, 0.9);
    render_frames(&mut engine, 1000);
    engine.note_off(60);
    render_frames(&mut engine, 2000);
    engine.note_off(55);
    render_frames(&mut engine, 2000);
    engine.note_on(72, 0.6);
    render_frames(&mut engine, 3000);
    engine.all_notes_off();
    render_frames(&mut engine, 2000);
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

// Setup controls are applied before note events. Ten renders match the previous
// implementation bit-for-bit. The osc-2-keyboard-off setup now coalesces tuning
// and keyboard tracking in one control update; its initial correction-history
// difference was measured below 6.79e-6 at divisors 1 and 4.
// All re-baselined when the desktop default filter became the Analog OTA Cascade
// and oversampling moved to the half-band resampler.
const DIGESTS: [[u64; 2]; 6] = [
    [0x9c34d6e4bd901569, 0xc9b5aff980d05a55],
    [0x6ef8c78215925a39, 0xc24d46af0e14c8c9],
    [0x75f8bd7d0b86c171, 0xcfe5630183785c21],
    [0x3bb37351cc0d7279, 0xa698d8d69a78322d],
    [0x672560ea58a9bbc1, 0x63bb490b31064c49],
    [0x64c307f97b8beabd, 0x71d8529414bc916d],
];

#[test]
fn glide_renders_match_the_explicit_control_schedule() {
    for (scenario, expected) in scenarios().iter().zip(DIGESTS) {
        for (divisor, expected) in [1, 4].into_iter().zip(expected) {
            let samples = render(scenario, divisor);
            let peak = samples
                .iter()
                .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
            assert!(peak > 0.01, "{} rendered silence", scenario.name);
            assert_eq!(
                digest(&samples),
                expected,
                "{} divisor {divisor}: {:#018x}",
                scenario.name,
                digest(&samples)
            );
        }
    }
}
