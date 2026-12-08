//! Voice-block layout and per-lane note state shared by instruments.

pub(crate) mod block_layout;
pub(crate) mod lanes;

pub use block_layout::{
    BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32, voice_pan_position,
};
pub(crate) use lanes::NoteGlide;
