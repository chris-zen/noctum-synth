//! Voice-block layout and per-lane note state shared by instruments.

pub mod block_layout;
pub mod lanes;

pub use block_layout::{
    BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32, voice_pan_position,
};
pub use lanes::NoteGlide;
