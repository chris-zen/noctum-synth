//! Rendering the voice blocks of a layer, whatever a voice is.
//!
//! An instrument implements [`RenderBlock`] for its block. [`render_blocks`]
//! runs a layer's blocks for one frame and sums them; [`super::phases`] runs
//! each block over many frames, so that blocks can go to different threads.

use crate::{
    VOICES_PER_BLOCK,
    profiling::RenderContext,
    voice::{VoiceAllocator, VoiceLanes},
};

/// Bit `lane` set for every lane of a block.
pub(super) const ALL_LANES: u8 = ((1u16 << VOICES_PER_BLOCK) - 1) as u8;

/// A voice block that renders audio.
pub trait RenderBlock: VoiceLanes {
    /// What the layer gives its blocks at each frame, such as wheel positions
    /// and modulation routings. The shared code passes it on unread.
    type Control<'a>: Copy;
    /// What the voices give their layer besides audio, such as modulation of
    /// its effects; `()` for nothing.
    type Sum: VoiceSum;

    /// Renders one frame of a block with at least one lane that is not silent:
    /// the stereo sum of its voices.
    fn render_frame(
        &mut self,
        control: Self::Control<'_>,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32);

    /// Advances a block by one frame while every lane is silent. No lane may
    /// start to sound here: only a note does that.
    fn advance_idle(
        &mut self,
        mode: IdleAdvance,
        control: Self::Control<'_>,
        ctx: &mut RenderContext<'_>,
    );

    /// What the last rendered frame gives the layer, summed over voices, and
    /// over how many.
    fn voice_sum(&self) -> (Self::Sum, usize);
}

/// Values added up over the voices of a layer.
pub trait VoiceSum: Copy + Send + Sync {
    const ZERO: Self;

    fn add(&mut self, other: Self);
}

impl VoiceSum for () {
    const ZERO: Self = ();

    fn add(&mut self, (): Self) {}
}

/// How a block without sounding voices advances for one frame.
///
/// In hardware the oscillator, filter, and DC-coupling stages keep running while
/// the VCA gate is closed. In software only blocks that are about to speak pay
/// that cost. The layer knows which those are; the block does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleAdvance {
    /// No note is expected soon: keep only what must stay in phase, such as
    /// free-running LFOs.
    Cold,
    /// A note is expected soon: run the full chain before the VCA, so that its
    /// state is settled.
    ///
    /// Without it, wide-pulse and asymmetric waveforms can click when the gate
    /// opens: a DC blocker and a filter need time at the upcoming waveform
    /// before the amplifier becomes audible.
    Warm,
}

/// Which idle blocks of a layer to keep warm.
#[derive(Clone, Copy)]
pub enum WarmBlocks<'a, const PACKS: usize> {
    /// The block that [`VoiceAllocator::allocate`] would give the next note.
    NextVoice(&'a VoiceAllocator<PACKS>),
    /// This many blocks from the first, for a unison stack.
    First(usize),
}

/// One frame of a layer's voices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionFrame<S> {
    pub left: f32,
    pub right: f32,
    pub sum: S,
    /// Voices that `sum` adds up.
    pub voices: usize,
}

impl<S: VoiceSum> RegionFrame<S> {
    pub(super) const SILENCE: Self = Self {
        left: 0.0,
        right: 0.0,
        sum: S::ZERO,
        voices: 0,
    };

    #[inline(always)]
    pub(super) fn add(&mut self, (left, right): (f32, f32), sum: S, voices: usize) {
        self.left += left;
        self.right += right;
        self.sum.add(sum);
        self.voices += voices;
    }
}

/// Renders one frame of a layer's blocks and sums those that sound.
// Inlined, so that it runs from the memory its caller is placed in.
#[inline(always)]
pub fn render_blocks<B: RenderBlock, const PACKS: usize>(
    blocks: &mut [B],
    warm: WarmBlocks<'_, PACKS>,
    control: B::Control<'_>,
    ctx: &mut RenderContext<'_>,
) -> RegionFrame<B::Sum> {
    let warm = match warm {
        WarmBlocks::NextVoice(voices) => {
            let next = voices.allocate(blocks);
            let block_index = VoiceAllocator::<PACKS>::voice_location(next).block_index;
            block_index..block_index + 1
        }
        WarmBlocks::First(count) => 0..count,
    };
    let mut frame = RegionFrame::SILENCE;
    for (block_index, block) in blocks.iter_mut().enumerate() {
        if silent_lanes(block) == ALL_LANES {
            let mode = if warm.contains(&block_index) {
                IdleAdvance::Warm
            } else {
                IdleAdvance::Cold
            };
            block.advance_idle(mode, control, ctx);
            continue;
        }
        let output = block.render_frame(control, ctx);
        let (sum, voices) = block.voice_sum();
        frame.add(output, sum, voices);
    }
    frame
}

/// Bit `lane` set for each silent lane.
#[inline(always)]
pub(super) fn silent_lanes(block: &impl VoiceLanes) -> u8 {
    let mut silent = 0;
    for lane in 0..VOICES_PER_BLOCK {
        if block.is_silent(lane) {
            silent |= 1 << lane;
        }
    }
    silent
}

#[cfg(test)]
pub(super) mod tests {
    use crate::voice::{NoteGlide, NoteStart, VoicesArrayOf};

    use super::*;

    #[test]
    fn sounding_blocks_are_summed_and_idle_ones_are_not() {
        let mut blocks = [Drone::default(), Drone::default(), Drone::default()];
        blocks[0].start(0, note(10));
        blocks[2].start(0, note(30));
        let frame = render(&mut blocks, WarmBlocks::First(0));
        assert_eq!((frame.left, frame.right), (40.0, -40.0));
        assert_eq!((frame.sum, frame.voices), (Notes(40), 2));
        assert_eq!(blocks[1].advanced, [IdleAdvance::Cold]);
    }

    #[test]
    fn the_block_of_the_next_voice_is_kept_warm() {
        let mut blocks: [Drone; 3] = Default::default();
        let mut voices = VoiceAllocator::<3>::new();
        for key in 0..VOICES_PER_BLOCK as u8 {
            voices.poly_note_on(&mut blocks, key, 1.0, None, false, true);
        }
        render(&mut blocks, WarmBlocks::NextVoice(&voices));
        assert!(blocks[0].advanced.is_empty());
        assert_eq!(blocks[1].advanced, [IdleAdvance::Warm]);
        assert_eq!(blocks[2].advanced, [IdleAdvance::Cold]);
    }

    #[test]
    fn the_first_blocks_are_kept_warm_for_a_stack() {
        let mut blocks: [Drone; 3] = Default::default();
        render(&mut blocks, WarmBlocks::First(2));
        let modes = blocks.map(|block| block.advanced[0]);
        assert_eq!(
            modes,
            [IdleAdvance::Warm, IdleAdvance::Warm, IdleAdvance::Cold]
        );
    }

    fn render(blocks: &mut [Drone; 3], warm: WarmBlocks<'_, 3>) -> RegionFrame<Notes> {
        render_blocks(blocks, warm, 1.0, &mut crate::create_render_context!())
    }

    pub fn note(note: u8) -> NoteStart {
        NoteStart {
            note,
            velocity: 1.0,
            key_press: true,
            tuning_cents: 0.0,
            glide: NoteGlide::default(),
        }
    }

    /// A block whose output is the sum of its notes times the control value.
    /// A lane falls silent by itself after `life` frames, if that is set.
    #[derive(Default)]
    pub struct Drone {
        pub notes: VoicesArrayOf<Option<u8>>,
        pub life: Option<usize>,
        pub advanced: heapless::Vec<IdleAdvance, 64>,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Notes(pub u32);

    impl VoiceSum for Notes {
        const ZERO: Self = Self(0);

        fn add(&mut self, other: Self) {
            self.0 += other.0;
        }
    }

    impl Drone {
        fn total(&self) -> u32 {
            self.notes
                .iter()
                .flatten()
                .map(|note| u32::from(*note))
                .sum()
        }
    }

    impl RenderBlock for Drone {
        type Control<'a> = f32;
        type Sum = Notes;

        fn render_frame(&mut self, level: f32, _: &mut RenderContext<'_>) -> (f32, f32) {
            let output = self.total() as f32 * level;
            if let Some(life) = &mut self.life {
                *life -= 1;
            }
            (output, -output)
        }

        fn advance_idle(&mut self, mode: IdleAdvance, _: f32, _: &mut RenderContext<'_>) {
            self.advanced.push(mode).unwrap();
        }

        fn voice_sum(&self) -> (Notes, usize) {
            (Notes(self.total()), self.notes.iter().flatten().count())
        }
    }

    impl VoiceLanes for Drone {
        fn active_note(&self, lane: usize) -> Option<u8> {
            self.notes[lane]
        }

        fn is_silent(&self, lane: usize) -> bool {
            self.notes[lane].is_none() || self.life == Some(0)
        }

        fn is_released(&self, lane: usize) -> bool {
            self.is_silent(lane)
        }

        fn has_pending(&self, _lane: usize) -> bool {
            false
        }

        fn start(&mut self, lane: usize, note: NoteStart) {
            self.notes[lane] = Some(note.note);
        }

        fn retrigger(&mut self, lane: usize, note: NoteStart) {
            self.start(lane, note);
        }

        fn steal(&mut self, lane: usize, note: NoteStart) {
            self.start(lane, note);
        }

        fn release(&mut self, lane: usize) {
            self.notes[lane] = None;
        }
    }
}
