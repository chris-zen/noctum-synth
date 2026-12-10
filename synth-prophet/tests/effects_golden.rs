//! Pins the exact output of every effect algorithm, so moving the effects
//! between crates or restructuring them can be shown not to change the sound.
//! A deliberate change to an effect's sound updates the hashes below.
#![cfg(all(not(feature = "fast-math"), not(target_arch = "arm")))]

use synth_prophet::rev2::{EffectModulation, EffectParams, EffectType, EffectsWithMemory};

const SECONDS: f32 = 1.5;

/// One FNV-1a hash of every output sample, per effect type, for each case.
const EXPECTED: [(&str, f32, usize, bool, [u64; 13]); 3] = [
    (
        "48k-full-memory",
        48_000.0,
        96_000,
        false,
        [
            0x579a79ea9306fb2d,
            0xe2d88d5ddc1db686,
            0x4c7b58c5b1d0e44b,
            0x9848325946419875,
            0x73116ab75cf63130,
            0x1e752947924d96f6,
            0xa94987eafd88a4a1,
            0xd34e9a6802d0903a,
            0xe42f625d9e3dc596,
            0x3cb147971c9133ab,
            0x6fa8dd9e8ed7d239,
            0xf61d268550eb25ad,
            0x5de3f848b0967bf1,
        ],
    ),
    (
        "48k-clock-sync",
        48_000.0,
        96_000,
        true,
        [
            0x66632a8015eb6765,
            0xd42167adeaf7b0fb,
            0xc806b3888c986b80,
            0x9848325946419875,
            0x73116ab75cf63130,
            0x1e752947924d96f6,
            0xa94987eafd88a4a1,
            0xd34e9a6802d0903a,
            0xe42f625d9e3dc596,
            0x3cb147971c9133ab,
            0x6fa8dd9e8ed7d239,
            0xf61d268550eb25ad,
            0x5de3f848b0967bf1,
        ],
    ),
    (
        "24k-small-memory",
        24_000.0,
        9_600,
        false,
        [
            0xd6f43964eef5ee63,
            0x9eac780621b77d8f,
            0x670fa0cc73357a82,
            0x90b1e537efc4d7e4,
            0x60d625d73e521440,
            0x328f00792e187e5f,
            0x86248950b4627686,
            0x107e231bfe7c7838,
            0x9f06c1c9a6fe0a20,
            0x82988b5814dbab9d,
            0x805f073142be3f1b,
            0x6b54f55749d2034f,
            0xd8828affbe2f44b4,
        ],
    ),
];

#[test]
fn every_effect_renders_exactly_as_pinned() {
    let mut mismatches = Vec::new();
    for (case, sample_rate, memory, clock_sync, expected) in EXPECTED {
        for (effect_type, expected) in EffectType::ALL.into_iter().zip(expected) {
            let actual = render_hash(effect_type, sample_rate, memory, clock_sync);
            if actual != expected {
                mismatches.push(format!(
                    "{case} {}: expected {expected:#018x}, got {actual:#018x}",
                    effect_type.name()
                ));
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Renders a deterministic signal through one effect while its parameters,
/// modulation, tempo and tracked note move, and hashes the output bits.
fn render_hash(effect_type: EffectType, sample_rate: f32, memory: usize, clock_sync: bool) -> u64 {
    let mut effects = EffectsWithMemory::new_with_memory(sample_rate, vec![0.0f32; memory]);
    effects.set_tempo_bpm(97.0);
    effects.set_params(EffectParams {
        enabled: true,
        effect_type,
        mix: 0.73,
        clock_sync,
        param1: 0.37,
        param2: 0.61,
    });
    let mut ctx = synth_core::create_render_context!();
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
        let (out_left, out_right) = effects.next(left, right, modulation, lowest_note, &mut ctx);
        for value in [out_left, out_right] {
            for byte in value.to_bits().to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}
