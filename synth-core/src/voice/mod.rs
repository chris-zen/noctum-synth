//! Voice-block layout and per-lane note state shared by instruments.

pub mod allocator;
pub mod block_layout;
pub mod key_router;
pub mod lanes;
pub mod phases;
pub mod player;
pub mod pool;
pub mod render;
pub mod setup_fade;
pub mod unison;
pub mod zone;

pub use allocator::{KeyStack, NoteStart, VoiceAllocator, VoiceLanes, VoiceLocation};
pub use block_layout::{
    BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32, voice_pan_position,
};
pub use key_router::KeyRouter;
pub use lanes::NoteGlide;
pub use player::{KeyGlide, NotePlayer, PlayerSettings, SequenceSlides, UnisonSettings};
pub use pool::{PoolBlock, VoicePool, VoiceRegion};
pub use render::{IdleAdvance, RegionFrame, RenderBlock, VoiceSum, WarmBlocks, render_blocks};
pub use setup_fade::{SETUP_FADE_FRAMES, SetupFade, SetupStep};
pub use unison::{
    CHORD_MEMORY_CAPACITY, ChordMemory, UnisonLanes, UnisonNote, UnisonVoicing, unison_detune_cents,
};
pub use zone::{KeyRange, LayerZone, LayerZones, layers_in};
