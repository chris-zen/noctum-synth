#![cfg(all(
    feature = "wide-4",
    feature = "filter-all",
    not(feature = "fast-math"),
    not(feature = "oscillator-polyblep")
))]

use synth_core::{ControlMessage, ParamId, SynthEngine};

type Engine = SynthEngine<4, 4096>;

struct Scenario {
    name: &'static str,
    params: &'static [(ParamId, f32)],
}

const BASE: &[(ParamId, f32)] = &[
    (ParamId::Osc1Enabled, 1.0),
    (ParamId::Osc2Enabled, 1.0),
    (ParamId::Osc1Waveform, 0.0),
    (ParamId::Osc2Waveform, 0.0),
    (ParamId::Osc2FineTune, 4.0),
    (ParamId::OscMix, 0.5),
    (ParamId::FilterCutoff, 1_500.0),
    (ParamId::FilterResonance, 0.3),
    (ParamId::FilterKeyTrack, 1.0),
    (ParamId::FilterEnvAmount, 0.4),
    (ParamId::AmpEgAttack, 0.005),
    (ParamId::AmpEgSustain, 0.8),
    (ParamId::AmpEgRelease, 0.1),
    (ParamId::GlideEnabled, 1.0),
];

fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "fixed rate glide on both oscillators",
            params: &[
                (ParamId::GlideMode, 0.0),
                (ParamId::Osc1Glide, 0.55),
                (ParamId::Osc2Glide, 0.55),
            ],
        },
        Scenario {
            name: "fixed time glide with different amounts",
            params: &[
                (ParamId::GlideMode, 2.0),
                (ParamId::Osc1Glide, 0.35),
                (ParamId::Osc2Glide, 0.9),
            ],
        },
        Scenario {
            name: "auto glide with osc 1 keyboard off",
            params: &[
                (ParamId::GlideMode, 1.0),
                (ParamId::Osc1Glide, 0.7),
                (ParamId::Osc2Glide, 0.7),
                (ParamId::Osc1KeyboardOn, 0.0),
            ],
        },
        Scenario {
            name: "osc 2 keyboard off with osc 1 glide only",
            params: &[
                (ParamId::GlideMode, 3.0),
                (ParamId::Osc1Glide, 0.8),
                (ParamId::Osc2Glide, 0.0),
                (ParamId::Osc2KeyboardOn, 0.0),
            ],
        },
        Scenario {
            name: "unison detune with glide",
            params: &[
                (ParamId::GlideMode, 0.0),
                (ParamId::Osc1Glide, 0.5),
                (ParamId::Osc2Glide, 0.5),
                (ParamId::UnisonEnabled, 1.0),
                (ParamId::UnisonDetune, 0.6),
            ],
        },
        Scenario {
            name: "last note priority with glide",
            params: &[
                (ParamId::GlideMode, 2.0),
                (ParamId::Osc1Glide, 0.6),
                (ParamId::Osc2Glide, 0.6),
                (ParamId::KeyMode, 4.0),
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

const DIGESTS: [[u64; 2]; 6] = [
    [0x968fb3c2889f5b59, 0x2e0af481925899a1],
    [0x40cfd48ca5e9f691, 0xd48514e891da91fd],
    [0x1e4dc2fd68cd9631, 0x653abc3dbce43e05],
    [0xfa82dff4ea192525, 0xac570b8dbab06d6d],
    [0xfe264634251355d9, 0x0c7dde5550211b71],
    [0xf867ab43679cda4d, 0x1250e463d1936c31],
];

#[test]
fn glide_renders_are_bit_identical_to_the_reference() {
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
