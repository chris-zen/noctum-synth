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
