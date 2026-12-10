//! Pins the exact output of every effect algorithm, so moving the effects
//! between crates or restructuring them can be shown not to change the sound.
//! A deliberate change to an effect's sound updates the hashes below.
#![cfg(all(not(feature = "fast-math"), not(target_arch = "arm")))]

use synth_core::control_clock::ControlClock;
use synth_prophet::rev2::{EffectModulation, EffectParams, EffectType, EffectsWithMemory};

const SECONDS: f32 = 1.5;

/// A rendering setup, and one FNV-1a hash of every output sample per effect
/// type in `EffectType::ALL` order.
struct Case {
    name: &'static str,
    sample_rate: f32,
    memory: usize,
    clock_sync: bool,
    /// Samples per control tick. The 24 kHz case uses the Daisy's divisor.
    control_divisor: u32,
    hashes: [u64; 13],
}

const CASES: [Case; 3] = [
    Case {
        name: "48k-full-memory",
        sample_rate: 48_000.0,
        memory: 96_000,
        clock_sync: false,
        control_divisor: 1,
        hashes: [
            0x6a57cc9f87cc9c11,
            0xa30ed946a7fe74ae,
            0x0989347b12272604,
            0x906ab8657f97b086,
            0x051cf339e9ec8343,
            0x9f937dbd36beb878,
            0x76e243b3647a3fed,
            0x74e4634069d0bd42,
            0xc5c1066c3eb657ec,
            0xccaceaf650fb1e14,
            0x7447e1097a6756ec,
            0xab6938c9fd51b5f9,
            0x7feb3a476290f937,
        ],
    },
    Case {
        name: "48k-clock-sync",
        sample_rate: 48_000.0,
        memory: 96_000,
        clock_sync: true,
        control_divisor: 1,
        hashes: [
            0x99426865b149951c,
            0x6b57d64f20f270fa,
            0x5cd2e9ee4f1f7160,
            0x906ab8657f97b086,
            0x051cf339e9ec8343,
            0x9f937dbd36beb878,
            0x76e243b3647a3fed,
            0x74e4634069d0bd42,
            0xc5c1066c3eb657ec,
            0xccaceaf650fb1e14,
            0x7447e1097a6756ec,
            0xab6938c9fd51b5f9,
            0x7feb3a476290f937,
        ],
    },
    Case {
        name: "24k-small-memory",
        sample_rate: 24_000.0,
        memory: 9_600,
        clock_sync: false,
        control_divisor: 8,
        hashes: [
            0xa5696bbabedc1dc3,
            0x9b3232016030b483,
            0xd18bd8e4c6b699de,
            0x5fa70b187b9d59c4,
            0x20360c44bcd6dc72,
            0x823c2fb656a64d3e,
            0x2962b543b71b7901,
            0xf8dfa4a3d82a29d1,
            0xb24fe518fd6f78a8,
            0xdc05230f945653e1,
            0x7482607f949d0932,
            0xc9a188995d1ab09b,
            0x7eb39645141208a6,
        ],
    },
];

#[test]
fn every_effect_renders_exactly_as_pinned() {
    let mut mismatches = Vec::new();
    for case in CASES {
        for (effect_type, expected) in EffectType::ALL.into_iter().zip(case.hashes) {
            let actual = render_hash(effect_type, &case);
            if actual != expected {
                mismatches.push(format!(
                    "{} {}: expected {expected:#018x}, got {actual:#018x}",
                    case.name,
                    effect_type.name()
                ));
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Renders a deterministic signal through one effect while its parameters,
/// modulation, tempo and tracked note move, and hashes the output bits.
fn render_hash(effect_type: EffectType, case: &Case) -> u64 {
    let sample_rate = case.sample_rate;
    let mut effects = EffectsWithMemory::new_with_memory(sample_rate, vec![0.0f32; case.memory]);
    effects.set_tempo_bpm(97.0);
    effects.set_params(EffectParams {
        enabled: true,
        effect_type,
        mix: 0.73,
        clock_sync: case.clock_sync,
        param1: 0.37,
        param2: 0.61,
    });
    let mut ctx = synth_core::create_render_context!();
    let mut clock = ControlClock::new(case.control_divisor);
    let frames = (sample_rate * SECONDS) as usize;
    let mut noise = 0x1234_5678_u32;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for frame in 0..frames {
        let progress = frame as f32 / frames as f32;
        if frame == frames * 2 / 3 {
            effects.set_param1(0.18);
            effects.set_tempo_bpm(143.0);
        }
        if frame == frames / 2 {
            effects.set_param2(0.12);
            effects.set_mix(0.4);
        }
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let white = (noise >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
        let phase = frame as f32 / sample_rate;
        let left = 0.6 * (std::f32::consts::TAU * 220.0 * phase).sin() + 0.2 * white;
        let right = 0.5 * (std::f32::consts::TAU * 331.0 * phase).sin() - 0.2 * white;
        let modulation = EffectModulation {
            mix: 0.1 * (std::f32::consts::TAU * 0.7 * phase).sin(),
            param1: 0.2 * progress,
            param2: -0.15 * progress,
        };
        let lowest_note = if progress < 0.6 { Some(45) } else { Some(81) };
        ctx.set_control_clock(clock);
        let (out_left, out_right) = effects.next(left, right, modulation, lowest_note, &mut ctx);
        clock.advance();
        for value in [out_left, out_right] {
            for byte in value.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}
