//! Storage for the voice blocks of an instrument, and the regions layers own.
//!
//! [`VoicePool`] builds, resets and hands out blocks of any type that
//! implements [`PoolBlock`]. Settings that only one instrument has are applied
//! by that instrument, in a loop over [`VoicePool::blocks_mut`].

use core::{ops::Range, ptr::addr_of_mut};

use crate::{
    VOICE_PACKS, VOICES_PER_BLOCK,
    voice::{VoicesArrayOf, block_layout::voice_index, voice_pan_position},
};

/// What a [`VoicePool`] needs from a voice block.
pub trait PoolBlock {
    /// Builds a block. [`Self::load_default_sound`] follows.
    /// `block_index` is its place in the pool, for seeds that must differ
    /// between voices. The block must start with its control rate equal to
    /// `sample_rate`: the pool calls [`Self::set_control_rate`] only for a
    /// different one.
    fn new_in_pool(sample_rate: f32, block_index: usize) -> Self;
    /// Makes a new block ready to play the instrument's default sound. Apart
    /// from building it, so that a large block is set up where it is stored
    /// and not in a second copy on the stack.
    fn load_default_sound(&mut self);
    /// Sets how many times per second the block updates its modulation.
    fn set_control_rate(&mut self, control_rate: f32);
    /// Places each voice in the stereo field, from -1 to 1, before any spread
    /// amount is applied.
    fn set_pan_positions(&mut self, positions: VoicesArrayOf<f32>);
}

/// Voice blocks shared by the layers of an instrument.
pub struct VoicePool<B, const PACKS: usize = VOICE_PACKS> {
    blocks: [B; PACKS],
    sample_rate: f32,
    control_divisor: u32,
}

impl<B, const PACKS: usize> VoicePool<B, PACKS> {
    #[inline]
    pub const fn blocks(&self) -> &[B; PACKS] {
        &self.blocks
    }

    #[inline]
    pub const fn blocks_mut(&mut self) -> &mut [B; PACKS] {
        &mut self.blocks
    }

    /// The blocks of `region`, which must lie inside the pool.
    #[inline]
    pub fn region(&self, region: VoiceRegion) -> &[B] {
        &self.blocks[region.packs()]
    }

    /// The blocks of `region`, which must lie inside the pool.
    #[inline]
    pub fn region_mut(&mut self, region: VoiceRegion) -> &mut [B] {
        &mut self.blocks[region.packs()]
    }
}

impl<B: PoolBlock, const PACKS: usize> VoicePool<B, PACKS> {
    const VALID_PACK_COUNT: () = assert!(PACKS > 0, "voice pool must contain at least one pack");

    /// Creates a pool with a non-zero compile-time pack count.
    pub fn new(sample_rate: f32) -> Self {
        let () = Self::VALID_PACK_COUNT;
        Self {
            blocks: core::array::from_fn(|block_index| {
                let mut block = B::new_in_pool(sample_rate, block_index);
                Self::set_up_block(&mut block, block_index);
                block
            }),
            sample_rate,
            control_divisor: 1,
        }
    }

    /// Builds the pool at `dst` one block at a time, as [`Self::new`] does by
    /// value, so no pool-sized temporary is made. For engines too large to
    /// build on the stack.
    ///
    /// # Safety
    ///
    /// `dst` must be valid for writes and aligned. Every field is written.
    pub unsafe fn write_new(dst: *mut Self, sample_rate: f32) {
        let () = Self::VALID_PACK_COUNT;
        // SAFETY: the caller's contract; every pointer is to a field of `*dst`
        // or to an element of its block array.
        unsafe {
            let blocks = addr_of_mut!((*dst).blocks).cast::<B>();
            for block_index in 0..PACKS {
                Self::write_block(blocks.add(block_index), sample_rate, block_index);
            }
            addr_of_mut!((*dst).sample_rate).write(sample_rate);
            addr_of_mut!((*dst).control_divisor).write(1);
        }
    }

    /// Replaces every block with a new one, keeping the control divisor.
    pub fn reset(&mut self) {
        for (block_index, block) in self.blocks.iter_mut().enumerate() {
            *block = B::new_in_pool(self.sample_rate, block_index);
            Self::set_up_block(block, block_index);
            if self.control_divisor != 1 {
                block.set_control_rate(self.sample_rate / self.control_divisor as f32);
            }
        }
    }

    /// Runs modulation once every `divisor` samples; envelopes, LFOs, and glide keep their times.
    pub fn set_control_divisor(&mut self, divisor: u32) {
        let divisor = divisor.max(1);
        if divisor == self.control_divisor {
            return;
        }
        self.control_divisor = divisor;
        let control_rate = self.sample_rate / divisor as f32;
        for block in &mut self.blocks {
            block.set_control_rate(control_rate);
        }
    }

    /// Spreads the voices of `region` over the stereo field as if they were
    /// the whole pool.
    pub fn set_region_pan_positions(&mut self, region: VoiceRegion) {
        let voice_count = region.voice_capacity();
        for (block_index, block) in self.region_mut(region).iter_mut().enumerate() {
            block.set_pan_positions(pan_positions(block_index, voice_count));
        }
    }

    /// # Safety
    ///
    /// `dst` must be valid for writes and aligned.
    #[inline(never)]
    unsafe fn write_block(dst: *mut B, sample_rate: f32, block_index: usize) {
        // SAFETY: the caller's contract.
        unsafe {
            dst.write(B::new_in_pool(sample_rate, block_index));
            Self::set_up_block(&mut *dst, block_index);
        }
    }

    fn set_up_block(block: &mut B, block_index: usize) {
        block.load_default_sound();
        block.set_pan_positions(pan_positions(block_index, PACKS * VOICES_PER_BLOCK));
    }
}

fn pan_positions(block_index: usize, voice_count: usize) -> VoicesArrayOf<f32> {
    core::array::from_fn(|lane| voice_pan_position(voice_index(block_index, lane), voice_count))
}

/// A block-aligned subregion of a [`VoicePool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceRegion {
    start_pack: usize,
    pack_count: usize,
}

impl VoiceRegion {
    #[inline]
    pub const fn all<const PACKS: usize>() -> Self {
        Self::from_packs(0, PACKS)
    }

    #[inline]
    pub const fn from_packs(start_pack: usize, pack_count: usize) -> Self {
        Self {
            start_pack,
            pack_count,
        }
    }

    #[inline]
    pub const fn start_pack(self) -> usize {
        self.start_pack
    }

    #[inline]
    pub const fn pack_count(self) -> usize {
        self.pack_count
    }

    #[inline]
    pub const fn voice_capacity(self) -> usize {
        self.pack_count * VOICES_PER_BLOCK
    }

    /// Pool indices of the region's blocks.
    #[inline]
    pub const fn packs(self) -> Range<usize> {
        self.start_pack..self.start_pack + self.pack_count
    }
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;

    #[test]
    fn a_pool_built_in_place_equals_one_built_by_value() {
        let mut place = MaybeUninit::<VoicePool<Probe, 3>>::uninit();
        // SAFETY: `place` is valid and aligned, and `write_new` fills it.
        let in_place = unsafe {
            VoicePool::write_new(place.as_mut_ptr(), SAMPLE_RATE);
            place.assume_init()
        };
        let by_value = VoicePool::<Probe, 3>::new(SAMPLE_RATE);
        assert_eq!(in_place.blocks(), by_value.blocks());
        assert_eq!(in_place.sample_rate, by_value.sample_rate);
        assert_eq!(in_place.control_divisor, by_value.control_divisor);
    }

    #[test]
    fn reset_rebuilds_the_blocks_and_keeps_the_control_divisor() {
        let mut pool = VoicePool::<Probe, 2>::new(SAMPLE_RATE);
        pool.set_control_divisor(4);
        let expected = *pool.blocks();
        for block in pool.blocks_mut() {
            *block = Probe::default();
        }
        pool.reset();
        assert_eq!(*pool.blocks(), expected);
        assert!(pool.blocks()[1].sound_loaded);
        assert_eq!(pool.blocks()[1].control_rate, SAMPLE_RATE / 4.0);
    }

    #[test]
    fn a_region_is_panned_as_a_whole_pool_and_leaves_the_rest_alone() {
        let mut pool = VoicePool::<Probe, 4>::new(SAMPLE_RATE);
        let before = *pool.blocks();
        let region = VoiceRegion::from_packs(1, 2);
        pool.set_region_pan_positions(region);

        let alone = VoicePool::<Probe, 2>::new(SAMPLE_RATE);
        for (block, expected) in pool.region(region).iter().zip(alone.blocks()) {
            assert_eq!(block.pan, expected.pan);
        }
        assert_eq!(pool.blocks()[0], before[0]);
        assert_eq!(pool.blocks()[3], before[3]);
    }

    /// A block that only records what the pool told it.
    #[derive(Debug, Default, Clone, Copy, PartialEq)]
    struct Probe {
        index: usize,
        sound_loaded: bool,
        control_rate: f32,
        pan: VoicesArrayOf<f32>,
    }

    impl PoolBlock for Probe {
        fn new_in_pool(sample_rate: f32, block_index: usize) -> Self {
            Self {
                index: block_index,
                sound_loaded: false,
                control_rate: sample_rate,
                pan: VoicesArrayOf::default(),
            }
        }

        fn load_default_sound(&mut self) {
            self.sound_loaded = true;
        }

        fn set_control_rate(&mut self, control_rate: f32) {
            self.control_rate = control_rate;
        }

        fn set_pan_positions(&mut self, positions: VoicesArrayOf<f32>) {
            self.pan = positions;
        }
    }
}
