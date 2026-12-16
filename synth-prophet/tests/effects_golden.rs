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
            0xe8c0bbdaf1f264ab,
            0x3ad7669d97dd9e8e,
            0x533ca10faad2da02,
            0xe4bf933b8a3c5da5,
            0x1941b537ddde8648,
            0xd9301bd602f44504,
            0x878457073b7111a1,
            0x112c3d927630dee1,
            0x92695a11c405f9e5,
            0x90720c84e0ca2993,
            0x38c1595ba4b8d044,
            0x1146bed06146759e,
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
            0x6d73488d51add8c7,
            0x3dd4b7a79be3e07a,
            0xfa05f8fed62c7ec2,
            0xe4bf933b8a3c5da5,
            0x1941b537ddde8648,
            0xd9301bd602f44504,
            0x878457073b7111a1,
            0x112c3d927630dee1,
            0x92695a11c405f9e5,
            0x90720c84e0ca2993,
            0x38c1595ba4b8d044,
            0x1146bed06146759e,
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
            0x28e3b7a5395461c2,
            0x29d3c510dbfe850c,
            0xfeb8b29609d4f830,
            0x818ccb6e352e9047,
            0x9aa39d4a6ff2e0b7,
            0xd0af9901701466d8,
            0x4ad6dfd9a8d6f52f,
            0x2d6b83a154a0bbbc,
            0x6faa2ca56c5b84a0,
            0x02a9a15ddb46a1b9,
            0x5f4f28532ab3aca6,
            0x07a15cbeddcf6dcf,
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
