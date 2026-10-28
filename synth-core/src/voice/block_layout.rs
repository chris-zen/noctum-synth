//! Size of a voice block and the types that follow from it.

use crate::{
    VOICE_COUNT,
    math::{
        WideF32,
        vector::{Vectorised, regs_for},
    },
};

/// Voices processed together by one [`VoiceBlock`](crate::VoiceBlock).
///
/// Eight, or 4 or 1 with the `voice-block-4` or `voice-block-1` feature (the
/// Daisy builds, whose single block is the whole voice pool). Independent of the
/// SIMD width, but a block must fill whole registers: `voice-block-4` needs
/// `wide-4` or `wide-1`, `voice-block-1` needs `wide-1`.
pub const VOICES_PER_BLOCK: usize = if cfg!(feature = "voice-block-1") {
    1
} else if cfg!(feature = "voice-block-4") {
    4
} else {
    8
};

/// SIMD registers that hold one block.
pub const BLOCK_REGISTERS: usize = regs_for(VOICES_PER_BLOCK, WideF32::LANES);

/// One `f32` per voice of a block.
pub type BlockF32 = Vectorised<WideF32, BLOCK_REGISTERS>;

/// One value per voice of a block, for state that is not worth a register.
pub type PerVoice<T> = [T; VOICES_PER_BLOCK];

/// Registers of the block the voice stages work on, until milestone 2.7.
///
/// Interim: the driver, oscillators and filters still process one `WideF32` of
/// voices per block, so the stages written against [`VoicesVecF32`] cannot yet use
/// the block size. M2.7 replaces `STAGE_REGISTERS`, `STAGE_VOICES`, `VoicesVecF32`
/// and `VoicesArrayOf` by `BLOCK_REGISTERS`, `VOICES_PER_BLOCK`, [`BlockF32`] and
/// [`PerVoice`], which is a rename, and deletes the `registers()[0]` conversions
/// at the oscillator and filter boundary.
pub(crate) const STAGE_REGISTERS: usize = 1;

/// Voices of the block the voice stages work on, see [`STAGE_REGISTERS`].
pub(crate) const STAGE_VOICES: usize = WideF32::LANES;

/// One `f32` per voice of the stage block, see [`STAGE_REGISTERS`].
pub(crate) type VoicesVecF32 = Vectorised<WideF32, STAGE_REGISTERS>;

/// One value per voice of the stage block, see [`STAGE_REGISTERS`].
pub(crate) type VoicesArrayOf<T> = [T; STAGE_VOICES];

/// The one register of a stage block, for the oscillators and filters that still
/// take a `WideF32` (M2.5, M2.6).
#[inline]
pub(crate) fn to_wide(values: VoicesVecF32) -> WideF32 {
    values.registers()[0]
}

/// A stage block from the one register an unmigrated oscillator or filter returns.
#[inline]
pub(crate) fn from_wide(values: WideF32) -> VoicesVecF32 {
    Vectorised::from_registers([values])
}

// A voice mask is a `u8` with one bit per voice.
const _: () = {
    assert!(VOICES_PER_BLOCK <= 8);
    assert!(BlockF32::LEN == VOICES_PER_BLOCK);
    assert!(VOICE_COUNT.is_multiple_of(VOICES_PER_BLOCK));
};

/// Index of a voice in the whole pool, from its block and its position in it.
#[allow(dead_code)] // Used by the voice migration from M2.4 on.
pub(crate) const fn voice_index(block_index: usize, voice_in_block: usize) -> usize {
    block_index * VOICES_PER_BLOCK + voice_in_block
}

/// Block and position in the block of a voice of the whole pool.
#[allow(dead_code)] // Used by the voice migration from M2.7 on.
pub(crate) const fn voice_location(voice: usize) -> (usize, usize) {
    let block_index = voice / VOICES_PER_BLOCK;
    // Not `%`: clippy rejects a modulo by a constant that is 1 in some builds.
    (block_index, voice - block_index * VOICES_PER_BLOCK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_per_block_follows_the_feature() {
        let expected = if cfg!(feature = "voice-block-1") {
            1
        } else if cfg!(feature = "voice-block-4") {
            4
        } else {
            8
        };
        assert_eq!(VOICES_PER_BLOCK, expected);
        assert_eq!(BLOCK_REGISTERS * WideF32::LANES, expected);
    }

    #[test]
    fn a_block_holds_one_element_per_voice() {
        assert_eq!(BlockF32::LEN, VOICES_PER_BLOCK);
        assert_eq!(BlockF32::REGISTERS, BLOCK_REGISTERS);
        let per_voice: PerVoice<u8> = [0; VOICES_PER_BLOCK];
        assert_eq!(per_voice.len(), BlockF32::LEN);
    }

    #[test]
    fn voice_index_and_location_are_inverse() {
        for voice in 0..VOICE_COUNT {
            let (block_index, voice_in_block) = voice_location(voice);
            assert!(voice_in_block < VOICES_PER_BLOCK);
            assert_eq!(voice_index(block_index, voice_in_block), voice);
        }
    }

    #[test]
    fn the_pool_is_a_whole_number_of_blocks() {
        assert!(VOICE_COUNT.is_multiple_of(VOICES_PER_BLOCK));
        assert_eq!(
            voice_location(VOICE_COUNT - 1).0,
            VOICE_COUNT / VOICES_PER_BLOCK - 1
        );
    }
}
