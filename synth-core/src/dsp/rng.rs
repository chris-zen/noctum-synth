use rand_core::Rng;
use rand_pcg::Pcg32;

pub(crate) struct DspRng {
    rng: Pcg32,
}

impl DspRng {
    pub(crate) fn new(state: u64, stream: u64) -> Self {
        Self {
            rng: Pcg32::new(state, stream),
        }
    }

    pub(crate) fn new_salted(state: u64, stream: u64, salt: u32) -> Self {
        let scramble = seed_scramble(salt);
        Self::new(state ^ scramble, stream ^ scramble.rotate_left(32))
    }

    /// Generator for one random stream of one voice, see [`voice_seed`].
    #[allow(dead_code)] // Used by the voice migration from M2.3 on.
    pub(crate) fn for_voice(voice: usize, role: usize) -> Self {
        let seed = voice_seed(voice, role);
        Self::new(seed, mix64(seed))
    }

    pub(crate) fn f32(&mut self) -> f32 {
        const SCALE: f32 = 1.0 / ((u32::MAX as f32) + 1.0);
        self.rng.next_u32() as f32 * SCALE
    }

    pub(crate) fn u32_inclusive(&mut self, min: u32, max: u32) -> u32 {
        if min >= max {
            return min;
        }

        let range = max - min + 1;
        min + (self.rng.next_u32() % range)
    }
}

pub(crate) const SEED_ROLES_PER_BLOCK: u32 = 8;

pub(crate) fn seed_salt(block_index: usize, role: usize) -> u32 {
    debug_assert!(role < SEED_ROLES_PER_BLOCK as usize);
    block_index as u32 * SEED_ROLES_PER_BLOCK + role as u32
}

pub(crate) fn seed_scramble(salt: u32) -> u64 {
    u64::from(salt).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// Initial state of the two-word white-noise generator of one voice.
///
/// Both words are non-zero, which the generator needs to leave zero.
#[allow(dead_code)] // Used by the voice migration from M2.3 on.
pub(crate) fn voice_noise_words(voice: usize, role: usize) -> (i32, i32) {
    let seed = voice_seed(voice, role);
    (non_zero(seed as i32), non_zero((mix64(seed) >> 32) as i32))
}

/// Seed of one random stream (`role`) of one voice.
///
/// Depends only on the voice's index in the whole pool and on the role, never on
/// how voices are grouped into blocks and registers, so a voice sounds the same
/// in every build.
#[allow(dead_code)] // Used by the voice migration from M2.3 on.
pub(crate) fn voice_seed(voice: usize, role: usize) -> u64 {
    debug_assert!(role < VOICE_SEED_ROLES);
    mix64((voice * VOICE_SEED_ROLES + role) as u64 + SEED_INCREMENT)
}

/// Streams a voice may seed, numbered from zero.
pub(crate) const VOICE_SEED_ROLES: usize = 256;

const SEED_INCREMENT: u64 = 0x9e37_79b9_7f4a_7c15;

/// SplitMix64 finaliser: a bijection that spreads nearby inputs.
fn mix64(value: u64) -> u64 {
    let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn non_zero(word: i32) -> i32 {
    if word == 0 { 1 } else { word }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_seeds_are_distinct_for_every_voice_and_role() {
        let mut seeds = [0u64; 64 * 8];
        for voice in 0..64 {
            for role in 0..8 {
                seeds[voice * 8 + role] = voice_seed(voice, role);
            }
        }
        seeds.sort_unstable();
        assert!(seeds.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn voice_seed_is_a_pure_function_of_voice_and_role() {
        assert_eq!(voice_seed(5, 3), voice_seed(5, 3));
        assert_ne!(voice_seed(5, 3), voice_seed(3, 5));
    }

    #[test]
    fn voice_noise_words_are_non_zero_and_differ_between_voices() {
        for voice in 0..64 {
            let (x1, x2) = voice_noise_words(voice, 2);
            assert_ne!(x1, 0);
            assert_ne!(x2, 0);
            assert_ne!(voice_noise_words(voice, 2), voice_noise_words(voice + 1, 2));
        }
    }

    #[test]
    fn voice_generators_start_decorrelated() {
        let mut first = DspRng::for_voice(0, 0);
        let mut second = DspRng::for_voice(1, 0);
        let differing = (0..16).filter(|_| first.f32() != second.f32()).count();
        assert_eq!(differing, 16);
    }

    #[test]
    fn voice_generator_output_is_uniform_enough() {
        let mut rng = DspRng::for_voice(7, 1);
        let count = 20_000;
        let mut sum = 0.0f64;
        let mut sum_squares = 0.0f64;
        for _ in 0..count {
            let value = f64::from(rng.f32());
            assert!((0.0..=1.0).contains(&value));
            sum += value;
            sum_squares += value * value;
        }
        let mean = sum / f64::from(count);
        let variance = sum_squares / f64::from(count) - mean * mean;
        assert!((mean - 0.5).abs() < 0.01, "mean {mean}");
        assert!((variance - 1.0 / 12.0).abs() < 0.005, "variance {variance}");
    }
}
