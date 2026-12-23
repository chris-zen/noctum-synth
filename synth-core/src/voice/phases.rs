//! Rendering each voice block over many frames, as a [`Chain`] that any thread
//! can run.
//!
//! The frames between two note events are a *segment*. A segment is divided
//! into equal *slices*, and every chain goes through them in order:
//!
//! - A voice block ([`BlockChain`]) renders the slice into its own buffer,
//!   with its own copy of the control clock. It needs no other chain while it
//!   sounds. The frames of a slice in which it is idle wait until every block
//!   of the layer has rendered its sounding frames of the slice: which idle
//!   block runs warm at a frame (the next allocation's block) depends on every
//!   block's silence.
//! - A chain that reads a layer's blocks, such as its effects, sums them with
//!   [`sum_blocks`] once they have rendered the slice.
//!
//! [`SegmentPlan`] says what each step waits for. Every sample sees the same
//! state and every sum keeps its order, so the output equals that of
//! [`render_blocks`](super::render::render_blocks) frame by frame.
//!
//! Silence is what makes the blocks independent within a segment: a silent
//! lane sounds again only through a note, which only happens at a segment's
//! start. So once a block is idle it stays idle for the rest of the segment,
//! and the warm block of each frame follows from the silence the blocks
//! record.

use core::{cell::UnsafeCell, ops::Range};

use crate::{
    VOICES_PER_BLOCK,
    control_clock::ControlClock,
    jobs::{Chain, ChainPlan, Needs},
    profiling::RenderContext,
    voice::{
        VoiceAllocator,
        render::{
            ALL_LANES, IdleAdvance, RegionFrame, RenderBlock, VoiceSum, WarmBlocks, silent_lanes,
        },
    },
};

const NO_NOTE: u8 = u8::MAX;

const _LANES_FIT_A_MASK: () = assert!(VOICES_PER_BLOCK <= 8, "lane masks are one byte");

/// How a segment is divided into slices, and what up to `CHAINS` chains wait
/// for. Chains are added in the order in which the runner gets them.
///
/// A chain's progress counts two per slice. A voice block is at an odd count
/// between its sounding frames of a slice and its idle ones.
pub struct SegmentPlan<const CHAINS: usize> {
    slices: u32,
    chains: heapless::Vec<ChainKind, CHAINS>,
}

/// A chain, with the chains of its layer's voice blocks.
enum ChainKind {
    Block { layer_blocks: Range<usize> },
    Reader { layer_blocks: Range<usize> },
}

impl<const CHAINS: usize> SegmentPlan<CHAINS> {
    pub const fn new(slices: u32) -> Self {
        Self {
            slices,
            chains: heapless::Vec::new(),
        }
    }

    /// Adds a [`BlockChain`] whose layer's blocks are the chains
    /// `layer_blocks`, itself included.
    pub fn push_block(&mut self, layer_blocks: Range<usize>) {
        self.push(ChainKind::Block { layer_blocks });
    }

    /// Adds a chain that reads the blocks `layer_blocks`, a slice per step.
    pub fn push_reader(&mut self, layer_blocks: Range<usize>) {
        self.push(ChainKind::Reader { layer_blocks });
    }

    fn push(&mut self, chain: ChainKind) {
        assert!(self.chains.push(chain).is_ok(), "too many chains");
    }
}

impl<const CHAINS: usize> ChainPlan for SegmentPlan<CHAINS> {
    #[inline(always)]
    fn end(&self) -> u32 {
        self.slices * 2
    }

    #[inline(always)]
    fn needs(&self, chain: usize, progress: u32) -> Option<Needs> {
        let (blocks, progress) = match &self.chains[chain] {
            ChainKind::Block { .. } if progress.is_multiple_of(2) => return None,
            // Idle frames: every block's silence in this slice.
            ChainKind::Block { layer_blocks } => (layer_blocks, progress),
            // Every block's sounding frames of this slice.
            ChainKind::Reader { layer_blocks } => (layer_blocks, progress + 1),
        };
        Some(Needs {
            chains: blocks.clone(),
            progress,
        })
    }
}

/// The frames of slice `slice` of a segment of `frames` frames.
#[inline]
pub fn slice_range(slice: u32, slices: u32, frames: usize) -> Range<usize> {
    let boundary = |slice: u32| frames * slice as usize / slices as usize;
    boundary(slice)..boundary(slice + 1)
}

/// What the blocks of a layer are given at each frame of a segment.
pub trait SegmentControl<B: RenderBlock>: Copy + Send {
    /// Frames of the segment.
    fn frames(&self) -> usize;
    fn at(&self, frame: usize) -> B::Control<'_>;
}

/// What the block chains of one layer share over a segment.
#[derive(Clone, Copy)]
pub struct LayerSegment<'a, S, C, const PACKS: usize, const FRAMES: usize> {
    /// The buffers of the layer's blocks, in block order.
    pub buffers: &'a [BlockBuffer<S, FRAMES>],
    pub warm: WarmBlocks<'a, PACKS>,
    pub control: C,
    pub slices: u32,
    /// The control clock at the first frame.
    pub clock: ControlClock,
}

/// One voice block over one segment.
pub struct BlockChain<'a, B: RenderBlock, C, const PACKS: usize, const FRAMES: usize> {
    progress: u32,
    block: &'a mut B,
    /// Which of the layer's blocks this is.
    index: usize,
    layer: LayerSegment<'a, B::Sum, C, PACKS, FRAMES>,
    /// The control clock at the next frame.
    clock: ControlClock,
    /// First frame at which the block is idle, once it is.
    idle_from: Option<usize>,
}

impl<'a, B, C, const PACKS: usize, const FRAMES: usize> BlockChain<'a, B, C, PACKS, FRAMES>
where
    B: RenderBlock,
    C: SegmentControl<B>,
{
    /// The chain of block `index` of a layer.
    ///
    /// # Safety
    ///
    /// The steps of the chains that share `layer.buffers` must run as a
    /// [`SegmentPlan`] with `layer.slices` slices orders them, in which each
    /// is a block of the same layer, and no two chains may have the same
    /// index.
    pub unsafe fn new(
        block: &'a mut B,
        index: usize,
        layer: LayerSegment<'a, B::Sum, C, PACKS, FRAMES>,
    ) -> Self {
        Self {
            progress: 0,
            block,
            index,
            clock: layer.clock,
            layer,
            idle_from: None,
        }
    }

    /// The frames of the slice up to the first at which the block is idle.
    fn render_sounding(&mut self, range: Range<usize>, ctx: &mut RenderContext<'_>) {
        let buffer = &self.layer.buffers[self.index];
        // SAFETY: only this chain writes this buffer, and the chains that read
        // the slice need the progress this step ends with.
        let frames = unsafe { buffer.write(range.clone()) };
        for (frame, output) in range.zip(frames) {
            if self.idle_from.is_none() {
                let silent = silent_lanes(self.block);
                if silent != ALL_LANES {
                    *output = self.render_frame(frame, silent, ctx);
                    self.clock.advance();
                    continue;
                }
                self.idle_from = Some(frame);
            }
            output.silent = ALL_LANES;
            output.sounding = false;
        }
    }

    /// The frames of the slice from the first at which the block is idle.
    fn render_idle(&mut self, range: Range<usize>, ctx: &mut RenderContext<'_>) {
        let start = range.start.max(self.idle_from.unwrap_or(range.end));
        for frame in start..range.end {
            // Only a note event wakes a silent lane; the slices rendered
            // ahead, and the warm blocks, assume that.
            debug_assert!(
                silent_lanes(self.block) == ALL_LANES,
                "an idle block sounded without an event"
            );
            ctx.set_control_clock(self.clock);
            let mode = if self.is_warm(frame) {
                IdleAdvance::Warm
            } else {
                IdleAdvance::Cold
            };
            self.block
                .advance_idle(mode, self.layer.control.at(frame), ctx);
            self.clock.advance();
        }
    }

    /// Whether the block, idle at `frame`, runs warm there.
    ///
    /// Some block is idle, so a silent lane exists and the allocation's first
    /// choice is decided by the silence of the layer's blocks alone.
    fn is_warm(&self, frame: usize) -> bool {
        let voices = match self.layer.warm {
            WarmBlocks::NextVoice(voices) => voices,
            WarmBlocks::First(count) => return self.index < count,
        };
        let next = voices.first_silent(self.layer.buffers.len(), |block| {
            // SAFETY: an idle step needs the sounding frames of this slice
            // from every block of the layer, and no chain writes them again.
            unsafe { self.layer.buffers[block].read(frame) }.silent
        });
        next.map(|voice| VoiceAllocator::<PACKS>::voice_location(voice).block_index)
            == Some(self.index)
    }

    fn render_frame(
        &mut self,
        frame: usize,
        silent: u8,
        ctx: &mut RenderContext<'_>,
    ) -> BlockFrame<B::Sum> {
        ctx.set_control_clock(self.clock);
        let (left, right) = self.block.render_frame(self.layer.control.at(frame), ctx);
        let (sum, voices) = self.block.voice_sum();
        let lowest_note = (0..VOICES_PER_BLOCK)
            .filter_map(|lane| self.block.active_note(lane))
            .fold(NO_NOTE, u8::min);
        BlockFrame {
            left,
            right,
            sum,
            voices: voices as u8,
            lowest_note,
            silent,
            sounding: true,
        }
    }
}

impl<B, C, const PACKS: usize, const FRAMES: usize> Chain for BlockChain<'_, B, C, PACKS, FRAMES>
where
    B: RenderBlock + Send,
    C: SegmentControl<B>,
{
    fn progress(&self) -> u32 {
        self.progress
    }

    fn step(&mut self, ctx: &mut RenderContext<'_>) {
        let frames = self.layer.control.frames();
        let range = slice_range(self.progress / 2, self.layer.slices, frames);
        if self.progress.is_multiple_of(2) {
            self.render_sounding(range, ctx);
            // A block that sounds to the end has no idle frames to wait with.
            self.progress += if self.idle_from.is_some() { 1 } else { 2 };
        } else {
            self.render_idle(range, ctx);
            self.progress += 1;
        }
    }
}

/// What a voice block rendered at one frame.
#[derive(Clone, Copy)]
struct BlockFrame<S> {
    left: f32,
    right: f32,
    sum: S,
    voices: u8,
    lowest_note: u8,
    /// Lanes silent before the frame.
    silent: u8,
    /// Rendered with its voices; otherwise idle and left out of the sum.
    sounding: bool,
}

/// A voice block's frames over a segment: its chain writes a slice while other
/// chains read the slices before it.
///
/// This is the only state two chains share while they run. Access goes frame
/// by frame through raw pointers, so that no reference ever covers frames
/// another thread may be writing.
pub struct BlockBuffer<S, const FRAMES: usize>(UnsafeCell<[BlockFrame<S>; FRAMES]>);

// SAFETY: every access is through `write` and `read`, whose callers keep
// writers and readers of a frame apart. Frames move between threads.
unsafe impl<S: Send + Sync, const FRAMES: usize> Sync for BlockBuffer<S, FRAMES> {}

impl<S: VoiceSum, const FRAMES: usize> Default for BlockBuffer<S, FRAMES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: VoiceSum, const FRAMES: usize> BlockBuffer<S, FRAMES> {
    pub const fn new() -> Self {
        let idle = BlockFrame {
            left: 0.0,
            right: 0.0,
            sum: S::ZERO,
            voices: 0,
            lowest_note: NO_NOTE,
            silent: ALL_LANES,
            sounding: false,
        };
        Self(UnsafeCell::new([idle; FRAMES]))
    }

    /// # Safety
    ///
    /// Until the returned frames are dropped, nothing else may access them;
    /// a later reader must come after them in the order of the chains' steps.
    #[allow(clippy::mut_from_ref)]
    unsafe fn write(&self, range: Range<usize>) -> &mut [BlockFrame<S>] {
        assert!(range.start <= range.end && range.end <= FRAMES);
        let first = self.0.get().cast::<BlockFrame<S>>();
        // SAFETY: the range is in the array; the caller has it alone.
        unsafe { core::slice::from_raw_parts_mut(first.add(range.start), range.len()) }
    }

    /// # Safety
    ///
    /// The frame must have been written before, in the order of the chains'
    /// steps, and must not be written again while chains run.
    #[inline(always)]
    unsafe fn read(&self, frame: usize) -> &BlockFrame<S> {
        assert!(frame < FRAMES);
        // SAFETY: the frame is in the array; the caller knows nobody writes it.
        unsafe { &*self.0.get().cast::<BlockFrame<S>>().add(frame) }
    }
}

/// One frame of a layer, summed over its blocks in block order, and the lowest
/// note that is held or about to start.
///
/// # Safety
///
/// Every block chain of the layer must have rendered its sounding frames of
/// the slice that holds `frame`, which is what a chain added with
/// [`SegmentPlan::push_reader`] waits for.
#[inline(always)]
pub unsafe fn sum_blocks<S: VoiceSum, const FRAMES: usize>(
    buffers: &[BlockBuffer<S, FRAMES>],
    frame: usize,
) -> (RegionFrame<S>, Option<u8>) {
    let mut total = RegionFrame::SILENCE;
    let mut lowest_note = NO_NOTE;
    for buffer in buffers {
        // SAFETY: the caller's contract; no chain writes the frame again.
        let block = unsafe { buffer.read(frame) };
        if !block.sounding {
            continue;
        }
        total.add(
            (block.left, block.right),
            block.sum,
            usize::from(block.voices),
        );
        lowest_note = lowest_note.min(block.lowest_note);
    }
    (total, (lowest_note != NO_NOTE).then_some(lowest_note))
}

#[cfg(test)]
mod tests {
    use crate::{
        jobs::{JobRunner, SerialJobs},
        voice::{
            VoiceLanes,
            render::{
                render_blocks,
                tests::{Drone, Notes, note},
            },
        },
    };

    use super::*;

    const FRAMES: usize = 40;

    #[test]
    fn slices_cover_the_segment_once() {
        for (frames, slices) in [(1, 1), (5, 5), (100, 3), (512, 16), (511, 16)] {
            let mut next = 0;
            for slice in 0..slices {
                let range = slice_range(slice, slices, frames);
                assert_eq!(range.start, next);
                assert!(!range.is_empty());
                next = range.end;
            }
            assert_eq!(next, frames);
        }
    }

    #[test]
    fn only_idle_frames_and_readers_wait() {
        let mut plan = SegmentPlan::<3>::new(2);
        plan.push_block(0..2);
        plan.push_block(0..2);
        plan.push_reader(0..2);
        assert_eq!(plan.end(), 4);
        assert_eq!(plan.needs(0, 2), None);
        let needs = |progress| {
            Some(Needs {
                chains: 0..2,
                progress,
            })
        };
        assert_eq!(plan.needs(1, 3), needs(3));
        assert_eq!(plan.needs(2, 2), needs(3));
    }

    #[test]
    fn chains_render_what_the_frame_by_frame_loop_does() {
        for slices in [1, 3, 7, FRAMES as u32] {
            let voices = VoiceAllocator::<3>::new();
            for warm in [WarmBlocks::NextVoice(&voices), WarmBlocks::First(2)] {
                let mut expected = drones();
                let expected_frames: [_; FRAMES] = core::array::from_fn(|frame| {
                    let ctx = &mut crate::create_render_context!();
                    render_blocks(&mut expected, warm, Ramp.at(frame), ctx)
                });

                let mut blocks = drones();
                let buffers = [const { BlockBuffer::<Notes, FRAMES>::new() }; 3];
                run(&mut blocks, &buffers, warm, slices);
                for (frame, expected) in expected_frames.iter().enumerate() {
                    // SAFETY: every chain has finished.
                    let (sum, _) = unsafe { sum_blocks(&buffers, frame) };
                    assert_eq!(sum, *expected, "frame {frame} of {slices} slices");
                }
                for (block, expected) in blocks.iter().zip(&expected) {
                    assert_eq!(block.advanced, expected.advanced);
                }
            }
        }
    }

    #[test]
    fn the_lowest_note_of_the_sounding_blocks_is_found() {
        let mut blocks = drones();
        let buffers = [const { BlockBuffer::<Notes, FRAMES>::new() }; 3];
        run(&mut blocks, &buffers, WarmBlocks::First(0), 4);
        // SAFETY: every chain has finished.
        let lowest = |frame| unsafe { sum_blocks(&buffers, frame) }.1;
        assert_eq!(
            [lowest(0), lowest(12), lowest(30)],
            [Some(40), Some(50), None]
        );
    }

    fn run(
        blocks: &mut [Drone; 3],
        buffers: &[BlockBuffer<Notes, FRAMES>],
        warm: WarmBlocks<'_, 3>,
        slices: u32,
    ) {
        let layer = LayerSegment {
            buffers,
            warm,
            control: Ramp,
            slices,
            clock: ControlClock::every_sample(),
        };
        let mut plan = SegmentPlan::<3>::new(slices);
        let mut chains = heapless::Vec::<_, 3>::new();
        for (index, block) in blocks.iter_mut().enumerate() {
            plan.push_block(0..3);
            // SAFETY: the plan orders the steps, and each index is used once.
            let chain = unsafe { BlockChain::new(block, index, layer) };
            assert!(chains.push(chain).is_ok());
        }
        SerialJobs.run_chains(&mut chains, &plan, &mut crate::create_render_context!());
    }

    /// Blocks that fall silent after 10 and 25 frames, and one that is idle.
    fn drones() -> [Drone; 3] {
        let mut blocks: [Drone; 3] = Default::default();
        blocks[0].start(0, note(40));
        blocks[0].life = Some(10);
        blocks[1].start(0, note(50));
        blocks[1].life = Some(25);
        blocks
    }

    /// A control value that differs at every frame.
    #[derive(Clone, Copy)]
    struct Ramp;

    impl SegmentControl<Drone> for Ramp {
        fn frames(&self) -> usize {
            FRAMES
        }

        fn at(&self, frame: usize) -> f32 {
            frame as f32
        }
    }
}
