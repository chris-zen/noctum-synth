//! Pins the exact output of every effect algorithm, so moving the effects
//! between crates or restructuring them can be shown not to change the sound.
//! A deliberate change to an effect's sound updates the hashes below.
#![cfg(all(not(feature = "fast-math"), not(target_arch = "arm")))]

use noctum_core::control_clock::ControlClock;
use noctum_hesper::instrument::{EffectModulation, EffectParams, EffectType, EffectsWithMemory};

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
            0xddc8b97d49b63696,
            0xb3e58d489b0299f4,
            0xdb1dd68f87ea6f5b,
            0x0344b48ca299322c,
            0x3fbdbf0c47b2d882,
            0x39757ec057a9e61a,
            0x4f4deb4097b03632,
            0x63dcd942c1d23e64,
            0xc7b7ce2283f71869,
            0xfc6ba5b802ea1e2b,
            0x9c19e2e2bd78af6b,
            0x940a0af389366a02,
            0xe05e9c170546a410,
        ],
    },
    Case {
        name: "48k-clock-sync",
        sample_rate: 48_000.0,
        memory: 96_000,
        clock_sync: true,
        control_divisor: 1,
        hashes: [
            0x1e4a24751fd1ab6c,
            0x335318a7350bda6d,
            0x1bd23669f9870dbb,
            0x0344b48ca299322c,
            0x3fbdbf0c47b2d882,
            0x39757ec057a9e61a,
            0x4f4deb4097b03632,
            0x63dcd942c1d23e64,
            0xc7b7ce2283f71869,
            0xfc6ba5b802ea1e2b,
            0x9c19e2e2bd78af6b,
            0x940a0af389366a02,
            0xe05e9c170546a410,
        ],
    },
    Case {
        name: "24k-small-memory",
        sample_rate: 24_000.0,
        memory: 9_600,
        clock_sync: false,
        control_divisor: 8,
        hashes: [
            0x1641a6064b6cc701,
            0x698a73941e8e5767,
            0x136511da6d50dd37,
            0x4ad1acc7332d7e71,
            0x4c63f60a2361d618,
            0xe31f21cb4060169e,
            0x24bdc12881ea29a0,
            0xcf5bc590559c9514,
            0x9481f6a631c5b851,
            0x0e86284c230c7281,
            0x72ac9c5ebd62e3f2,
            0x51a5fada280b2414,
            0xe1081adbdbda73c5,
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

/// The test signal's sine. `f32::sin` calls the operating system's maths library, which
/// rounds differently on macOS and Linux; `libm` is the same on every platform.
fn sin(x: f32) -> f32 {
    libm::sinf(x)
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
    let mut ctx = noctum_core::create_render_context!();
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
        let left = 0.6 * sin(std::f32::consts::TAU * 220.0 * phase) + 0.2 * white;
        let right = 0.5 * sin(std::f32::consts::TAU * 331.0 * phase) - 0.2 * white;
        let modulation = EffectModulation {
            mix: 0.1 * sin(std::f32::consts::TAU * 0.7 * phase),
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
