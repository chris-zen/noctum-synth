use crate::{
    dsp::rng::seed_scramble,
    math::{WideF32, WideI32},
};

/// Scales a signed 32-bit lane to the bipolar `[-1, 1)` range.
const NOISE_SCALE: f32 = 2.0 / 0xffff_ffffu32 as f32;
const SEEDS: [i32; 8] = [
    0x67452301u32 as i32,
    0x98badcfeu32 as i32,
    0x70f4f854u32 as i32,
    0x1f83d9abu32 as i32,
    0xefcdab89u32 as i32,
    0x10325476u32 as i32,
    0xe1e9f0a7u32 as i32,
    0x5be0cd19u32 as i32,
];

/// A 4-lane (SIMD) white-noise generator.
///
/// Each lane runs an independent copy of the fast xorshift generator from
/// Will Pirkle's SynthLab `NoiseGenerator::doWhiteNoise`, seeded distinctly so
/// the lanes produce decorrelated noise.
pub struct WhiteNoise {
    x1: WideI32,
    x2: WideI32,
}

impl Default for WhiteNoise {
    fn default() -> Self {
        Self::new_seeded(0)
    }
}

impl WhiteNoise {
    pub(crate) fn new_seeded(seed_salt: u32) -> Self {
        let scramble = seed_scramble(seed_salt) as i32;
        Self {
            x1: WideI32::new(core::array::from_fn(|lane| SEEDS[lane] ^ scramble)),
            x2: WideI32::new(core::array::from_fn(|lane| {
                SEEDS[(lane + 4) % SEEDS.len()] ^ scramble.rotate_left(16)
            })),
        }
    }

    /// Advances all lanes and returns 4 lanes of uniform white noise in
    /// `[-1, 1)`.
    pub fn render_audio(&mut self) -> WideF32 {
        white_noise(&mut self.x1, &mut self.x2)
    }
}

/// Advances the per-lane xorshift state and returns the next bipolar white
/// sample for each lane.
///
/// Integer XOR/add wrap on overflow, as the generator requires.
fn white_noise(x1: &mut WideI32, x2: &mut WideI32) -> WideF32 {
    *x1 = *x1 ^ *x2;
    let output = x2.round_float() * WideF32::splat(NOISE_SCALE);
    *x2 = *x2 + *x1;
    output
}

/// Filters white noise into pink noise per lane using Paul Kellet's 3-pole
/// approximation, scaled to keep the output within `[-1, 1]`.
///
/// `bn` holds the three per-lane filter poles and persists across calls.
#[expect(dead_code)]
fn pink_filter(bn: &mut [WideF32; 3], white: WideF32) -> WideF32 {
    bn[0] = WideF32::splat(0.99765) * bn[0] + white * WideF32::splat(0.0990460);
    bn[1] = WideF32::splat(0.96300) * bn[1] + white * WideF32::splat(0.2965164);
    bn[2] = WideF32::splat(0.57000) * bn[2] + white * WideF32::splat(1.0526913);
    (bn[0] + bn[1] + bn[2] + white * WideF32::splat(0.1848)) * WideF32::splat(0.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salt_zero_matches_default_and_other_salts_differ() {
        let mut default = WhiteNoise::default();
        let mut salt_zero = WhiteNoise::new_seeded(0);
        let mut salt_one = WhiteNoise::new_seeded(1);

        let default_bits = default.render_audio().to_array().map(f32::to_bits);
        assert_eq!(
            default_bits,
            salt_zero.render_audio().to_array().map(f32::to_bits)
        );
        assert_ne!(
            default_bits,
            salt_one.render_audio().to_array().map(f32::to_bits)
        );
    }
}
