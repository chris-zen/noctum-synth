//! Voice-block layout and per-lane note state shared by instruments.

pub mod allocator;
pub mod block_layout;
pub mod lanes;
pub mod phases;
pub mod pool;
pub mod render;
pub mod unison;

pub use allocator::{NoteStart, VoiceAllocator, VoiceLanes, VoiceLocation};
pub use block_layout::{
    BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32, voice_pan_position,
};
pub use lanes::NoteGlide;
pub use pool::{PoolBlock, VoicePool, VoiceRegion};
pub use render::{IdleAdvance, RegionFrame, RenderBlock, VoiceSum, WarmBlocks, render_blocks};
pub use unison::{UnisonLanes, UnisonNote, UnisonVoicing, unison_detune_cents};
