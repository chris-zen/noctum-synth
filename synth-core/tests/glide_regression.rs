#![cfg(all(
    feature = "wide-4",
    feature = "filter-all",
    not(feature = "fast-math"),
    not(feature = "oscillator-polyblep")
))]

use synth_core::{ControlMessage, ParamId, SynthEngine, VOICE_PACKS};

type Engine = SynthEngine<VOICE_PACKS, 4096>;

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
const DIGESTS: [[u64; 2]; 6] = [
    [0x32a97a0e9280500d, 0x2eec43700a001c69],
    [0x9e51022730c324c9, 0x3e0f5172f6f1bfd1],
    [0x7bedde0d68caee39, 0xb6b86890977b3d51],
    [0x494436f086453b29, 0x1535b7d207c224fd],
    [0x9fd636fb224df771, 0xd413f54270410bc1],
    [0x1d60b689e22065f1, 0x2efc4a1f268e9b59],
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
