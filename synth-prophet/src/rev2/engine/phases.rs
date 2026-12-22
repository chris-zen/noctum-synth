//! Rendering a period in phases (`render-phases`).
//!
//! The per-sample render runs the whole graph one frame at a time. Here the
//! same work is split into phases that need no threads, so that an executor
//! can run the expensive ones on several:
//!
//! 1. **Plan** (conductor): the layers' sequencers run ahead for up to
//!    [`PLAN_FRAMES`] frames without touching the voice pool. The plan keeps
//!    each event with its frame, and the gated sequencer's outputs (slew
//!    included) for every frame.
//! 2. **Segments**: the plan is cut at every event frame. At a segment's first
//!    frame the conductor applies that frame's events (voice allocation, note
//!    on and off), so allocation sees the pool exactly as the per-sample
//!    render does: every block rendered up to the frame before, none at the
//!    frame.
//! 3. **Chains** (in parallel): a segment is divided into equal *slices* of at
//!    most [`SLICE_FRAMES`] frames (unless the host sets another cap with
//!    [`SynthEngineWithMemory::set_slice_frames`]), and every voice block and
//!    every layer's effects go through them in order, as a
//!    [`Chain`] each:
//!    - A voice block ([`BlockChain`]) renders the slice into its own buffer,
//!      with its own copy of the control clock. It needs no other chain while
//!      it sounds. The frames of a slice in which it is idle wait until every
//!      block of the layer has rendered its sounding frames of the slice:
//!      which idle block runs warm at a frame (the next allocation's block)
//!      depends on every block's silence.
//!    - A layer's effects ([`EffectsChain`]) sum the layer's blocks in block
//!      order, once they have rendered the slice, and run the effects.
//! 4. **Finish** (conductor): layer sum, limiter, master volume and the
//!    topology fade, then the rate adapter and interleaving.
//!
//! The output is bit-identical to the per-sample render: every sample sees
//! the same state and every sum keeps its order, whatever the slices.
//! [`SerialExecutor`] runs the chains on the calling thread; a parallel
//! [`JobRunner`] (the host crate `synth-parallel`) changes only who runs them.
//! Slices let it share out four equal blocks over three threads, and run the
//! effects of one slice beside the voices of the next.
//!
//! Silence is what makes the blocks independent within a segment: a silent
//! lane (no pending note, gate closed, amplifier envelope idle, no audible VCA
//! bias) sounds again only through a note event, which only happens at a
//! segment's start. So once a block is idle it stays idle for the rest of the
//! segment, and the warm block of each frame follows from the silence the
//! blocks record.

use core::{cell::UnsafeCell, ops::Range};

use synth_core::{
    VOICES_PER_BLOCK,
    control_clock::ControlClock,
    jobs::{Chain, ChainPlan, JobRunner, Needs, PhasedEngine},
    profiling::{RenderContext, RenderStage},
};

use crate::rev2::{
    EffectModulation,
    layer::{EVENTS_PER_FRAME, EffectsSection, LayerEvent, LayerVoices},
    sequencer::model::GATED_TRACK_COUNT,
    voice::{IdleAdvance, PerformanceModulation, VoiceBlock},
};

use super::{MIX_BUS_GAIN, SynthEngineWithMemory, output_sample};

/// Runs every chain on the calling thread.
pub use synth_core::jobs::SerialJobs as SerialExecutor;

/// Frames one plan covers at most. A longer host buffer is rendered as
/// several plans; the output does not depend on this length.
pub const PLAN_FRAMES: usize = 512;
/// Frames one slice of a segment covers at most, unless the host sets another
/// cap. Chosen on the Orange Pi Zero 2W with three and four threads: 64 leaves
/// threads waiting at the end of a period, 16 gains less than 1% more.
pub const SLICE_FRAMES: usize = 32;
/// Voice blocks and layers together that the phases can render.
const MAX_CHAINS: usize = 34;
/// Events one plan holds. A plan stops early rather than drop one.
const PLANNED_EVENTS: usize = 64;
const ALL_LANES: u8 = ((1u16 << VOICES_PER_BLOCK) - 1) as u8;
const NO_NOTE: u8 = u8::MAX;

const _LANES_FIT_A_MASK: () = assert!(VOICES_PER_BLOCK <= 8, "lane masks are one byte");

/// A run of frames between two event frames, counted from the plan's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: usize,
    pub frames: usize,
}

/// How a segment is divided into slices, and what the chains wait for.
///
/// A chain's progress counts two per slice. A voice block is at an odd count
/// between its sounding frames of a slice and its idle ones.
struct SegmentPlan {
    slices: u32,
    chains: heapless::Vec<ChainKind, MAX_CHAINS>,
}

/// A chain, with the chains of its layer's voice blocks.
enum ChainKind {
    Block { layer_blocks: Range<usize> },
    Effects { layer_blocks: Range<usize> },
}

impl ChainPlan for SegmentPlan {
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
            ChainKind::Effects { layer_blocks } => (layer_blocks, progress + 1),
        };
        Some(Needs {
            chains: blocks.clone(),
            progress,
        })
    }
}

/// The frames of slice `slice` of a segment of `frames` frames.
fn slice_range(slice: u32, slices: u32, frames: usize) -> Range<usize> {
    let boundary = |slice: u32| frames * slice as usize / slices as usize;
    boundary(slice)..boundary(slice + 1)
}

/// The work of one chain over a segment.
enum RenderChain<'a, const PACKS: usize> {
    Block(BlockChain<'a, PACKS>),
    Effects(EffectsChain<'a>),
}

impl<const PACKS: usize> Chain for RenderChain<'_, PACKS> {
    fn progress(&self) -> u32 {
        match self {
            Self::Block(chain) => chain.progress,
            Self::Effects(chain) => chain.progress,
        }
    }

    fn step(&mut self, ctx: &mut RenderContext<'_>) {
        match self {
            Self::Block(chain) => chain.step(ctx),
            Self::Effects(chain) => chain.step(ctx),
        }
    }
}

/// One voice block over one segment.
struct BlockChain<'a, const PACKS: usize> {
    progress: u32,
    slices: u32,
    block: &'a mut VoiceBlock,
    /// The buffers of the layer's blocks, in block order, and which is this
    /// block's.
    layer_buffers: &'a [BlockBuffer],
    region_index: usize,
    layer: LayerVoices<'a, PACKS>,
    /// One of the blocks a unison group keeps warm.
    unison_warm: bool,
    /// The gated outputs of each frame of the segment.
    sequence: &'a [[f32; GATED_TRACK_COUNT]],
    /// The control clock at the next frame.
    clock: ControlClock,
    /// First frame at which the block is idle, once it is.
    idle_from: Option<usize>,
}

impl<const PACKS: usize> BlockChain<'_, PACKS> {
    fn step(&mut self, ctx: &mut RenderContext<'_>) {
        let range = slice_range(self.progress / 2, self.slices, self.sequence.len());
        if self.progress.is_multiple_of(2) {
            self.render_sounding(range, ctx);
            // A block that sounds to the end has no idle frames to wait with.
            self.progress += if self.idle_from.is_some() { 1 } else { 2 };
        } else {
            self.render_idle(range, ctx);
            self.progress += 1;
        }
    }

    /// The frames of the slice up to the first at which the block is idle.
    fn render_sounding(&mut self, range: Range<usize>, ctx: &mut RenderContext<'_>) {
        let buffer = &self.layer_buffers[self.region_index];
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
            let mode = if self.unison_warm || self.is_next_allocation(frame) {
                IdleAdvance::Warm
            } else {
                IdleAdvance::Cold
            };
            let performance = self.performance_at(frame);
            self.block
                .advance_idle(mode, performance, self.layer.modulation, ctx);
            self.clock.advance();
        }
    }

    /// Whether the next note would go to this block, by the silence of every
    /// block of the layer before `frame`.
    fn is_next_allocation(&self, frame: usize) -> bool {
        let warm = self.layer.warm_poly_block(|block| {
            // SAFETY: an idle step needs the sounding frames of this slice
            // from every block of the layer, and no chain writes them again.
            unsafe { self.layer_buffers[block].read(frame) }.silent
        });
        warm == Some(self.region_index)
    }

    fn render_frame(
        &mut self,
        frame: usize,
        silent: u8,
        ctx: &mut RenderContext<'_>,
    ) -> BlockFrame {
        ctx.set_control_clock(self.clock);
        let performance = self.performance_at(frame);
        let (left, right) = self.block.next(performance, self.layer.modulation, ctx);
        let (effects, lanes) = self.block.effect_modulation();
        let mut lowest_note = NO_NOTE;
        self.block
            .for_each_active_note(|note| lowest_note = lowest_note.min(note));
        BlockFrame {
            left,
            right,
            effects,
            lanes: lanes as u8,
            lowest_note,
            silent,
            sounding: true,
        }
    }

    fn performance_at(&self, frame: usize) -> PerformanceModulation {
        PerformanceModulation {
            sequence: self.sequence[frame],
            ..self.layer.performance
        }
    }
}

/// One layer's block sum and effects over one segment.
struct EffectsChain<'a> {
    progress: u32,
    slices: u32,
    section: EffectsSection<'a>,
    /// The buffers of the layer's blocks, in block order.
    blocks: &'a [BlockBuffer],
    memory: &'a mut [f32],
    output: &'a mut [(f32, f32)],
    /// The control clock at the next frame.
    clock: ControlClock,
}

impl EffectsChain<'_> {
    fn step(&mut self, ctx: &mut RenderContext<'_>) {
        for frame in slice_range(self.progress / 2, self.slices, self.output.len()) {
            ctx.set_control_clock(self.clock);
            let mut left = 0.0f32;
            let mut right = 0.0f32;
            let mut effects = EffectModulation::default();
            let mut lanes = 0;
            let mut lowest_note = NO_NOTE;
            for buffer in self.blocks {
                // SAFETY: this step needs the slice from every block of the
                // layer, and no chain writes it again.
                let block = unsafe { buffer.read(frame) };
                if !block.sounding {
                    continue;
                }
                left += block.left;
                right += block.right;
                effects.add(block.effects);
                lanes += usize::from(block.lanes);
                lowest_note = lowest_note.min(block.lowest_note);
            }
            let effect_modulation = self.section.set_modulation(effects, lanes);
            let lowest_active_note = (lowest_note != NO_NOTE).then_some(lowest_note);
            synth_core::profiler_begin!(ctx, RenderStage::Effects);
            let left = left * MIX_BUS_GAIN;
            let right = right * MIX_BUS_GAIN;
            let program_volume = self.section.program_volume.render_audio();
            let (left, right) = self.section.effects.next(
                left,
                right,
                self.memory,
                effect_modulation,
                lowest_active_note,
                ctx,
            );
            synth_core::profiler_end!(ctx, RenderStage::Effects);
            self.output[frame] = (left * program_volume, right * program_volume);
            self.clock.advance();
        }
        self.progress += 2;
    }
}

/// What a voice block rendered at one frame.
#[derive(Clone, Copy)]
struct BlockFrame {
    left: f32,
    right: f32,
    effects: EffectModulation,
    lanes: u8,
    lowest_note: u8,
    /// Lanes silent before the frame.
    silent: u8,
    /// Rendered with its voices; otherwise idle and left out of the sum.
    sounding: bool,
}

impl BlockFrame {
    const IDLE: Self = Self {
        left: 0.0,
        right: 0.0,
        effects: EffectModulation {
            mix: 0.0,
            param1: 0.0,
            param2: 0.0,
        },
        lanes: 0,
        lowest_note: NO_NOTE,
        silent: ALL_LANES,
        sounding: false,
    };
}

/// A voice block's frames over a segment: its chain writes a slice while other
/// chains read the slices before it.
///
/// This is the only state two chains share while they run. Access goes frame
/// by frame through raw pointers, so that no reference ever covers frames
/// another thread may be writing.
struct BlockBuffer(UnsafeCell<[BlockFrame; PLAN_FRAMES]>);

// SAFETY: every access is through `write` and `read`, whose callers keep
// writers and readers of a frame apart.
unsafe impl Sync for BlockBuffer {}

impl BlockBuffer {
    const fn new() -> Self {
        Self(UnsafeCell::new([BlockFrame::IDLE; PLAN_FRAMES]))
    }

    /// # Safety
    ///
    /// Until the returned frames are dropped, nothing else may access them;
    /// a later reader must come after them in the order of the chains' steps.
    #[allow(clippy::mut_from_ref)]
    unsafe fn write(&self, range: Range<usize>) -> &mut [BlockFrame] {
        assert!(range.start <= range.end && range.end <= PLAN_FRAMES);
        let first = self.0.get().cast::<BlockFrame>();
        // SAFETY: the range is in the array; the caller has it alone.
        unsafe { core::slice::from_raw_parts_mut(first.add(range.start), range.len()) }
    }

    /// # Safety
    ///
    /// The frame must have been written before, in the order of the chains'
    /// steps, and must not be written again while chains run.
    #[inline(always)]
    unsafe fn read(&self, frame: usize) -> &BlockFrame {
        assert!(frame < PLAN_FRAMES);
        // SAFETY: the frame is in the array; the caller knows nobody writes it.
        unsafe { &*self.0.get().cast::<BlockFrame>().add(frame) }
    }
}

/// The engine's state for rendering in phases: the plan and every buffer,
/// sized at construction.
pub(crate) struct RenderPhases<const PACKS: usize, const LAYERS: usize> {
    plan: PeriodPlan<LAYERS>,
    /// Frames one slice covers at most, 1 to [`PLAN_FRAMES`].
    slice_frames: usize,
    blocks: [BlockBuffer; PACKS],
    layer_output: [[(f32, f32); PLAN_FRAMES]; LAYERS],
    /// The plan's frames at the internal rate, before the rate adapter.
    output: [(f32, f32); PLAN_FRAMES],
}

impl<const PACKS: usize, const LAYERS: usize> RenderPhases<PACKS, LAYERS> {
    const _CHAINS_FIT: () = assert!(PACKS + LAYERS <= MAX_CHAINS, "too many voice blocks");

    pub(crate) const fn new() -> Self {
        let () = Self::_CHAINS_FIT;
        Self {
            plan: PeriodPlan::new(),
            slice_frames: SLICE_FRAMES,
            blocks: [const { BlockBuffer::new() }; PACKS],
            layer_output: [[(0.0, 0.0); PLAN_FRAMES]; LAYERS],
            output: [(0.0, 0.0); PLAN_FRAMES],
        }
    }
}

struct PeriodPlan<const LAYERS: usize> {
    /// Frames planned.
    frames: usize,
    /// Frames that render; after them the topology change silences the rest.
    live: usize,
    /// Next frame to render.
    cursor: usize,
    events: heapless::Vec<PlannedEvent, PLANNED_EVENTS>,
    next_event: usize,
    /// The gated outputs of every planned frame, per layer.
    sequence: [[[f32; GATED_TRACK_COUNT]; PLAN_FRAMES]; LAYERS],
}

impl<const LAYERS: usize> PeriodPlan<LAYERS> {
    const fn new() -> Self {
        Self {
            frames: 0,
            live: 0,
            cursor: 0,
            events: heapless::Vec::new(),
            next_event: 0,
            sequence: [[[0.0; GATED_TRACK_COUNT]; PLAN_FRAMES]; LAYERS],
        }
    }
}

#[derive(Clone, Copy)]
struct PlannedEvent {
    frame: u16,
    layer: u8,
    event: LayerEvent,
}

impl<Memory, const PACKS: usize, const LAYERS: usize> SynthEngineWithMemory<Memory, PACKS, LAYERS>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
{
    /// Sets how many frames one slice of a segment covers at most, clamped to 1
    /// to [`PLAN_FRAMES`]; the default is [`SLICE_FRAMES`]. Shorter slices share
    /// the work out more evenly between threads but cost more hand-overs; the
    /// output is the same for every value.
    pub fn set_slice_frames(&mut self, frames: usize) {
        self.phases.slice_frames = frames.clamp(1, PLAN_FRAMES);
    }

    /// The slice cap set by [`Self::set_slice_frames`].
    pub fn slice_frames(&self) -> usize {
        self.phases.slice_frames
    }

    /// Renders `buffer` (whole frames of `channels` samples) in phases, the
    /// chains run by `runner`, and silences what is left after them.
    pub(super) fn render_phased(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        ctx: &mut RenderContext<'_>,
        runner: &mut impl JobRunner,
    ) {
        let whole = buffer.len() / channels * channels;
        let (frames, remainder) = buffer.split_at_mut(whole);
        for chunk in frames.chunks_mut(PLAN_FRAMES * channels) {
            let internal = self.internal_frames(chunk.len() / channels);
            self.render_internal(internal, ctx, runner);
            let mut rendered = self.phases.output.iter();
            for frame in chunk.chunks_exact_mut(channels) {
                if self.rate_adapter.needs_render() {
                    let next = rendered.next().copied().unwrap_or_default();
                    self.rate_adapter.submit(next);
                }
                let (left, right) = self.rate_adapter.output();
                self.rate_adapter.advance();
                if channels == 1 {
                    frame[0] = (0.5 * (left + right)).clamp(-1.0, 1.0);
                } else {
                    for (channel, sample) in frame.iter_mut().enumerate() {
                        *sample = if channel % 2 == 0 { left } else { right };
                    }
                }
            }
        }
        // Never leave what the host had in the buffer: it may be old audio.
        remainder.fill(0.0);
    }

    /// Frames the DSP renders for `output_frames` frames out of the rate
    /// adapter, as the per-sample loop would ask for them.
    fn internal_frames(&self, output_frames: usize) -> usize {
        let mut adapter = self.rate_adapter.clone();
        let mut frames = 0;
        for _ in 0..output_frames {
            if adapter.needs_render() {
                adapter.submit((0.0, 0.0));
                frames += 1;
            }
            adapter.advance();
        }
        frames
    }

    /// Renders `frames` (at most [`PLAN_FRAMES`]) internal-rate frames into
    /// the output buffer.
    fn render_internal(
        &mut self,
        frames: usize,
        ctx: &mut RenderContext<'_>,
        runner: &mut impl JobRunner,
    ) {
        self.has_rendered_audio |= frames > 0;
        let mut done = 0;
        while done < frames {
            let planned = self.plan_period(frames - done);
            while let Some(segment) = self.begin_segment() {
                self.render_segment(segment, done, ctx, runner);
            }
            let plan = &self.phases.plan;
            for frame in plan.live..plan.frames {
                self.phases.output[done + frame] = (0.0, 0.0);
                self.control_clock.advance();
            }
            done += planned;
        }
    }

    /// Phase 1: runs the rendered layers' sequencers ahead for up to `frames`
    /// frames and records their events and gated outputs. Returns the frames
    /// planned: fewer when the event list fills up.
    pub(crate) fn plan_period(&mut self, frames: usize) -> usize {
        let frames = frames.min(PLAN_FRAMES);
        // The topology fade can end inside the period; the per-sample render
        // is silent from the frame after it, without running the layers.
        let mut transition = self.transition;
        let mut live = 0;
        while live < frames && !transition.needs_apply() {
            transition.advance();
            live += 1;
        }
        let rendered = self.rendered_layers();
        let plan = &mut self.phases.plan;
        plan.events.clear();
        plan.next_event = 0;
        plan.cursor = 0;
        let mut planned = frames;
        for frame in 0..live {
            if plan.events.len() + LAYERS * EVENTS_PER_FRAME > PLANNED_EVENTS {
                planned = frame;
                live = frame;
                break;
            }
            for (index, layer) in self.layers.iter_mut().enumerate() {
                if rendered & (1 << index) == 0 {
                    continue;
                }
                layer.plan_frame(|event| {
                    let pushed = plan.events.push(PlannedEvent {
                        frame: frame as u16,
                        layer: index as u8,
                        event,
                    });
                    debug_assert!(pushed.is_ok(), "room was kept for a frame's events");
                });
                plan.sequence[index][frame] = layer.performance().sequence;
            }
        }
        plan.frames = planned;
        plan.live = live;
        planned
    }

    /// Phase 2 (conductor): applies the events at the next segment's first
    /// frame and returns the segment, or `None` when the plan's live frames
    /// are rendered.
    pub(crate) fn begin_segment(&mut self) -> Option<Segment> {
        let plan = &mut self.phases.plan;
        let start = plan.cursor;
        if start >= plan.live {
            return None;
        }
        while let Some(planned) = plan.events.get(plan.next_event)
            && usize::from(planned.frame) == start
        {
            self.layers[usize::from(planned.layer)]
                .apply_planned_event(&mut self.voice_pool, planned.event);
            plan.next_event += 1;
        }
        let next_event = plan
            .events
            .get(plan.next_event)
            .map_or(plan.live, |planned| usize::from(planned.frame));
        let end = next_event.min(plan.live);
        plan.cursor = end;
        Some(Segment {
            start,
            frames: end - start,
        })
    }

    fn render_segment(
        &mut self,
        segment: Segment,
        output_offset: usize,
        ctx: &mut RenderContext<'_>,
        runner: &mut impl JobRunner,
    ) {
        self.run_chains(segment, ctx, runner);
        self.finish_segment(segment, output_offset, ctx);
    }

    /// Phase 3: the voice blocks and effects of every rendered layer over a
    /// segment.
    fn run_chains(
        &mut self,
        segment: Segment,
        ctx: &mut RenderContext<'_>,
        runner: &mut impl JobRunner,
    ) {
        let rendered = self.rendered_layers();
        let clock = self.control_clock;
        let memory = self.effects_memory.as_mut();
        let half = memory.len() / LAYERS;
        let mut memories = memory.chunks_exact_mut(half);
        let RenderPhases {
            plan,
            slice_frames,
            blocks: buffers,
            layer_output,
            ..
        } = &mut self.phases;
        let buffers = &*buffers;
        let slices = segment.frames.div_ceil(*slice_frames) as u32;
        let mut segment_plan = SegmentPlan {
            slices,
            chains: heapless::Vec::new(),
        };
        let mut chains = heapless::Vec::<RenderChain<'_, PACKS>, MAX_CHAINS>::new();
        // The effects come after every block, so that a runner that takes the
        // chains in turn finds the voices of a slice before its effects.
        let mut effects_chains = heapless::Vec::<_, LAYERS>::new();
        let mut blocks = self.voice_pool.blocks_mut().iter_mut().enumerate();
        // Layers use disjoint regions of the pool, in layer order.
        for ((index, layer), output) in self.layers.iter_mut().enumerate().zip(layer_output) {
            let memory = memories.next().unwrap_or_default();
            if rendered & (1 << index) == 0 {
                continue;
            }
            let (voices, section) = layer.split_for_render();
            let region = voices.region;
            let layer_buffers = &buffers[region.packs()];
            let first_chain = chains.len();
            let layer_blocks = first_chain..first_chain + region.pack_count();
            let unison_warm_blocks = voices.unison_warm_blocks();
            let region_blocks = blocks
                .by_ref()
                .skip_while(|(pack, _)| *pack < region.start_pack())
                .take(region.pack_count());
            for (region_index, (_, block)) in region_blocks.enumerate() {
                let chain = BlockChain {
                    progress: 0,
                    slices,
                    block,
                    layer_buffers,
                    region_index,
                    layer: voices,
                    unison_warm: region_index < unison_warm_blocks,
                    sequence: &plan.sequence[index][segment.start..segment.start + segment.frames],
                    clock,
                    idle_from: None,
                };
                let kind = ChainKind::Block {
                    layer_blocks: layer_blocks.clone(),
                };
                push(&mut chains, RenderChain::Block(chain));
                push(&mut segment_plan.chains, kind);
            }
            // What the chains share relies on this.
            assert_eq!(chains.len(), layer_blocks.end, "layer regions overlap");
            let chain = EffectsChain {
                progress: 0,
                slices,
                section,
                blocks: layer_buffers,
                memory,
                output: &mut output[..segment.frames],
                clock,
            };
            push(&mut effects_chains, (chain, layer_blocks));
        }
        for (chain, layer_blocks) in effects_chains {
            push(&mut chains, RenderChain::Effects(chain));
            push(
                &mut segment_plan.chains,
                ChainKind::Effects { layer_blocks },
            );
        }
        runner.run_chains(&mut chains, &segment_plan, ctx);
    }

    /// Phase 4 (conductor): sums the layers, then limiter, master volume and
    /// topology fade, frame by frame.
    fn finish_segment(
        &mut self,
        segment: Segment,
        output_offset: usize,
        ctx: &mut RenderContext<'_>,
    ) {
        let rendered = self.rendered_layers();
        for frame in 0..segment.frames {
            let (mixed_left, mixed_right) = if LAYERS == 1 {
                self.phases.layer_output[0][frame]
            } else {
                let mut mixed = (0.0, 0.0);
                for (index, output) in self.phases.layer_output.iter().enumerate() {
                    if rendered & (1 << index) != 0 {
                        mixed.0 += output[frame].0;
                        mixed.1 += output[frame].1;
                    }
                }
                mixed
            };
            synth_core::profiler_begin!(ctx, RenderStage::MasterOutput);
            let (left, right) = self.output_limiter.next(mixed_left, mixed_right);
            self.transition.advance();
            let gain = self.master_volume.render_audio() * self.transition.gain;
            let output = (output_sample(left * gain), output_sample(right * gain));
            synth_core::profiler_end!(ctx, RenderStage::MasterOutput);
            self.phases.output[output_offset + segment.start + frame] = output;
            self.control_clock.advance();
        }
    }

    /// Bit `index` set for each layer the engine renders.
    fn rendered_layers(&self) -> u8 {
        if LAYERS == 1 { 1 } else { self.rendered_mask() }
    }
}

impl<Memory, const PACKS: usize, const LAYERS: usize> PhasedEngine
    for SynthEngineWithMemory<Memory, PACKS, LAYERS>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
{
    #[inline(always)]
    fn process_interleaved_with_jobs(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        runner: &mut impl JobRunner,
    ) {
        self.process_interleaved_with(buffer, channels, runner);
    }
}

fn push<T, const N: usize>(list: &mut heapless::Vec<T, N>, item: T) {
    if list.push(item).is_err() {
        unreachable!("room for every block and layer");
    }
}

fn silent_lanes(block: &VoiceBlock) -> u8 {
    let mut silent = 0;
    for lane in 0..VOICES_PER_BLOCK {
        if block.is_lane_silent(lane) {
            silent |= 1 << lane;
        }
    }
    silent
}

#[cfg(test)]
mod tests {
    use synth_core::jobs::{ChainPlan, Needs};

    use crate::rev2::engine::phases::{ChainKind, SegmentPlan, slice_range};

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
    fn only_idle_frames_and_effects_wait() {
        let plan = SegmentPlan {
            slices: 2,
            chains: heapless::Vec::from_iter([
                ChainKind::Block { layer_blocks: 0..2 },
                ChainKind::Block { layer_blocks: 0..2 },
                ChainKind::Effects { layer_blocks: 0..2 },
            ]),
        };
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
}
