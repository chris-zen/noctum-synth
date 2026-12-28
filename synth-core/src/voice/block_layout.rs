//! Size of a voice block and the types that follow from it.

use crate::math::{
    WideF32,
    vector::{Vectorised, regs_for},
};

/// Voices processed together by one voice block.
///
/// As many as one SIMD register has lanes with `wide-4`, the default: a block is
/// the finest share of the voices that a layer can have. Eight otherwise, with
/// `wide-8` and in the scalar shapes. A `voice-block-1` to `voice-block-4`
/// feature sets it (the Daisy builds); a block must fill whole registers, so
/// `voice-block-4` needs `wide-4`, `wide-2` or `wide-1`, `voice-block-3` needs
/// `wide-3` or `wide-1`, and `voice-block-2` needs `wide-2` or `wide-1`.
pub const VOICES_PER_BLOCK: usize = if cfg!(feature = "voice-block-1") {
    1
} else if cfg!(feature = "voice-block-2") {
    2
} else if cfg!(feature = "voice-block-3") {
    3
} else if cfg!(any(feature = "voice-block-4", feature = "wide-4")) {
    4
} else {
    8
};

/// SIMD registers that hold one block.
pub const BLOCK_REGISTERS: usize = regs_for(VOICES_PER_BLOCK, WideF32::LANES);

/// One `f32` per voice of a block.
pub type VoicesVecF32 = Vectorised<WideF32, BLOCK_REGISTERS>;

/// One value per voice of a block, for state that is not worth a register.
pub type VoicesArrayOf<T> = [T; VOICES_PER_BLOCK];

// A voice mask is a `u8` with one bit per voice.
const _: () = {
    assert!(VOICES_PER_BLOCK <= 8);
    assert!(VoicesVecF32::LEN == VOICES_PER_BLOCK);
};

/// Return the deterministic spread coefficient for one physical voice.
///
/// Voices alternate right/left. Each pair moves one equal step toward center,
/// with the step size derived from the available polyphony. `voice_count` is
/// expected to be a non-zero even number, as all engine configurations contain
/// four-lane voice blocks.
pub const fn voice_pan_position(voice_index: usize, voice_count: usize) -> f32 {
    if voice_count == 0 {
        return 0.0;
    }
    let pair_count = voice_count.div_ceil(2);
    let wrapped_index = voice_index % voice_count;
    let pair_index = wrapped_index / 2;
    let magnitude = (pair_count - pair_index) as f32 / pair_count as f32;
    if wrapped_index.is_multiple_of(2) {
        magnitude
    } else {
        -magnitude
    }
}

/// Index of a voice in the whole pool, from its block and its position in it.
pub const fn voice_index(block_index: usize, voice_in_block: usize) -> usize {
    block_index * VOICES_PER_BLOCK + voice_in_block
}

/// Block and position in the block of a voice of the whole pool.
pub const fn voice_location(voice: usize) -> (usize, usize) {
    let block_index = voice / VOICES_PER_BLOCK;
    // Not `%`: clippy rejects a modulo by a constant that is 1 in some builds.
    (block_index, voice - block_index * VOICES_PER_BLOCK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{VOICE_COUNT, VOICE_PACKS};

    #[test]
    fn voices_per_block_follows_the_feature() {
        let expected = if cfg!(feature = "voice-block-1") {
            1
        } else if cfg!(feature = "voice-block-2") {
            2
        } else if cfg!(feature = "voice-block-3") {
            3
        } else if cfg!(any(feature = "voice-block-4", feature = "wide-4")) {
            4
        } else {
            8
        };
        assert_eq!(VOICES_PER_BLOCK, expected);
        assert_eq!(BLOCK_REGISTERS * WideF32::LANES, expected);
    }

    #[test]
    fn a_block_holds_one_element_per_voice() {
        assert_eq!(VoicesVecF32::LEN, VOICES_PER_BLOCK);
        assert_eq!(VoicesVecF32::REGISTERS, BLOCK_REGISTERS);
        let per_voice: VoicesArrayOf<u8> = [0; VOICES_PER_BLOCK];
        assert_eq!(per_voice.len(), VoicesVecF32::LEN);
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
    fn the_last_voice_is_in_the_last_block() {
        assert_eq!(VOICE_COUNT, VOICE_PACKS * VOICES_PER_BLOCK);
        assert_eq!(voice_location(VOICE_COUNT - 1).0, VOICE_PACKS - 1);
    }
}
