//! Rendering a period in phases (`render-phases`).
//!
//! The per-sample render runs the whole graph one frame at a time. Here the
//! same work is split into phases that need no threads, so that an executor
//! can run the expensive ones on several:
//!
//! 1. **Plan** (conductor): the layers' sequencers run ahead for up to
//!    [`PLAN_FRAMES`] frames without touching the voice pool. The plan keeps
//!    each event with its frame, the gated sequencer's outputs (slew included)
//!    for every frame, and the values of the patterns' rows where they change.
//! 2. **Segments**: the plan is cut at every event frame. At a segment's first
//!    frame the conductor applies that frame's events (voice allocation, note
//!    on and off), so allocation sees the pool exactly as the per-sample
//!    render does: every block rendered up to the frame before, none at the
//!    frame.
//! 3. **Chains** (in parallel): a segment is divided into equal *slices* of at
//!    most [`SLICE_FRAMES`] frames (unless the host sets another cap with
//!    [`SynthEngineWithMemory::set_slice_frames`]), and every voice block and
//!    every layer's effects go through them in order, as a [`Chain`] each:
//!    - The voice blocks are [`synth_core::voice::phases`]' [`BlockChain`]s,
//!      which render each slice into their own buffers.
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

use core::borrow::BorrowMut;

use synth_core::{
    control_clock::ControlClock,
    jobs::{Chain, JobRunner, PhasedEngine},
    profiling::{RenderContext, RenderStage},
    sequencer::{GLIDE_FRAMES, MAX_ROWS, PatternBank, RowValues},
    voice::phases::{
        self, BlockChain, LayerSegment, SegmentControl, SegmentPlan, slice_range, sum_blocks,
    },
};

use crate::rev2::{
    EffectModulation, ProgramPatterns,
    layer::{EVENTS_PER_FRAME, EffectsSection, LayerEngine, LayerEvent},
    voice::{PatchModulation, PerformanceModulation, VoiceBlock, VoiceControl},
};

use super::{MIX_BUS_GAIN, SynthEngineWithMemory, output_sample, patterns_of};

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
/// Values of a layer's pattern rows that one plan holds: enough for values that
/// glide all the time, and for steps between. A power of two, as every frame of
/// every voice block looks its values up.
const MAX_ROW_VALUES: usize = 128;
const _: () = assert!(MAX_ROW_VALUES > PLAN_FRAMES / GLIDE_FRAMES as usize + 32);

/// A voice block's frames over a segment.
type BlockBuffer = phases::BlockBuffer<EffectModulation, PLAN_FRAMES>;

/// A run of frames between two event frames, counted from the plan's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: usize,
    pub frames: usize,
}

/// The work of one chain over a segment.
enum RenderChain<'a, const PACKS: usize> {
    Block(BlockChain<'a, VoiceBlock, VoiceSegment<'a>, PACKS, PLAN_FRAMES>),
    Effects(EffectsChain<'a>),
}

impl<const PACKS: usize> Chain for RenderChain<'_, PACKS> {
    fn progress(&self) -> u32 {
        match self {
            Self::Block(chain) => chain.progress(),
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

/// What a layer gives its voice blocks over one segment.
#[derive(Clone, Copy)]
struct VoiceSegment<'a> {
    performance: PerformanceModulation<'static>,
    modulation: &'a PatchModulation,
    /// The place of the pattern's values in `row_values`, at each frame of the
    /// segment.
    rows: &'a [u8],
    row_values: &'a [RowValues; MAX_ROW_VALUES],
}

impl SegmentControl<VoiceBlock> for VoiceSegment<'_> {
    fn frames(&self) -> usize {
        self.rows.len()
    }

    #[inline(always)]
    fn at(&self, frame: usize) -> VoiceControl<'_> {
        let rows = usize::from(self.rows[frame]);
        VoiceControl {
            performance: PerformanceModulation {
                rows: &self.row_values[rows % MAX_ROW_VALUES],
                ..self.performance
            },
            modulation: self.modulation,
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
            // SAFETY: the plan has this step wait for the slice from every
            // block of the layer.
            let (voices, lowest_active_note) = unsafe { sum_blocks(self.blocks, frame) };
            let effect_modulation = self.section.set_modulation(&voices);
            synth_core::profiler_begin!(ctx, RenderStage::Effects);
            let left = voices.left * MIX_BUS_GAIN;
            let right = voices.right * MIX_BUS_GAIN;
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
    /// The place of a layer's row values in `row_values`, at every planned
    /// frame.
    rows: [[u8; PLAN_FRAMES]; LAYERS],
    row_values: [PlannedRows; LAYERS],
}

impl<const LAYERS: usize> PeriodPlan<LAYERS> {
    const fn new() -> Self {
        Self {
            frames: 0,
            live: 0,
            cursor: 0,
            events: heapless::Vec::new(),
            next_event: 0,
            rows: [[0; PLAN_FRAMES]; LAYERS],
            row_values: [PlannedRows::EMPTY; LAYERS],
        }
    }

    /// Plans a frame of one layer, and returns whether the plan must end after
    /// it.
    // Not inline: in the loop over the layers the compiler keeps the address of
    // every field it reads, and computes them all again for each frame.
    #[inline(never)]
    fn add_frame<const PACKS: usize>(
        &mut self,
        layer: &mut LayerEngine<PACKS>,
        bank: Option<&PatternBank>,
        index: usize,
        frame: usize,
    ) -> bool {
        layer.plan_frame(
            || bank,
            |event| {
                let pushed = self.events.push(PlannedEvent {
                    frame: frame as u16,
                    layer: index as u8,
                    event,
                });
                debug_assert!(pushed.is_ok(), "room was kept for a frame's events");
            },
        );
        let row_values = &mut self.row_values[index];
        let mut full = false;
        if let Some(values) = layer.take_changed_row_values() {
            full = row_values.push(values);
        }
        self.rows[index][frame] = row_values.last;
        // Another pattern moves other parameters, which the voices only take
        // between two plans.
        full || layer.is_pattern_switch_due()
    }
}

/// The values of a layer's pattern rows over the plan. They change at few
/// frames, so each frame has the place of its values here.
struct PlannedRows {
    values: [RowValues; MAX_ROW_VALUES],
    last: u8,
}

impl PlannedRows {
    const EMPTY: Self = Self {
        values: [[0.0; MAX_ROWS]; MAX_ROW_VALUES],
        last: 0,
    };

    /// Starts a plan with the values from before it.
    fn start(&mut self, values: &RowValues) {
        self.values[0] = *values;
        self.last = 0;
    }

    /// Takes the values from the next frame on, and returns whether there is no
    /// room for others.
    // Rare, so kept out of the loop over the frames.
    #[inline(never)]
    fn push(&mut self, values: &RowValues) -> bool {
        self.last += 1;
        self.values[usize::from(self.last)] = *values;
        usize::from(self.last) + 1 == MAX_ROW_VALUES
    }
}

#[derive(Clone, Copy)]
struct PlannedEvent {
    frame: u16,
    layer: u8,
    event: LayerEvent,
}

impl<Memory, const PACKS: usize, const LAYERS: usize, Patterns>
    SynthEngineWithMemory<Memory, PACKS, LAYERS, Patterns>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
    Patterns: BorrowMut<ProgramPatterns>,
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
    /// frames and records their events and row values. Returns the frames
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
        let rendered = self.keys.zones().enabled();
        let banks: [_; LAYERS] = core::array::from_fn(|index| {
            patterns_of(&self.patterns, self.applied.program_layer::<LAYERS>(index))
        });
        let plan = &mut self.phases.plan;
        plan.events.clear();
        plan.next_event = 0;
        plan.cursor = 0;
        if live > 0 {
            for (index, layer) in self.layers.iter_mut().enumerate() {
                if rendered & (1 << index) != 0
                    && layer.is_pattern_switch_due()
                    && let Some(bank) = banks[index]
                {
                    layer.switch_pattern(&mut self.voice_pool, bank);
                }
            }
        }
        for (rows, layer) in plan.row_values.iter_mut().zip(&self.layers) {
            rows.start(layer.row_values());
        }
        let mut planned = frames;
        let mut full = false;
        for frame in 0..live {
            if full || plan.events.len() + LAYERS * EVENTS_PER_FRAME > PLANNED_EVENTS {
                planned = frame;
                live = frame;
                break;
            }
            for (index, layer) in self.layers.iter_mut().enumerate() {
                if rendered & (1 << index) != 0 {
                    full |= plan.add_frame(layer, banks[index], index, frame);
                }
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
        let rendered = self.keys.zones().enabled();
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
        let mut segment_plan = SegmentPlan::<MAX_CHAINS>::new(slices);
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
            let frames = segment.start..segment.start + segment.frames;
            let layer_segment = LayerSegment {
                buffers: layer_buffers,
                warm: voices.warm,
                control: VoiceSegment {
                    performance: voices.performance,
                    modulation: voices.modulation,
                    rows: &plan.rows[index][frames],
                    row_values: &plan.row_values[index].values,
                },
                slices,
                clock,
            };
            let region_blocks = blocks
                .by_ref()
                .skip_while(|(pack, _)| *pack < region.start_pack())
                .take(region.pack_count());
            for (region_index, (_, block)) in region_blocks.enumerate() {
                // SAFETY: the plan gets the chains in the same order, each with
                // its layer's blocks, and the runner keeps to the plan.
                let chain = unsafe { BlockChain::new(block, region_index, layer_segment) };
                push(&mut chains, RenderChain::Block(chain));
                segment_plan.push_block(layer_blocks.clone());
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
            segment_plan.push_reader(layer_blocks);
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
        let rendered = self.keys.zones().enabled();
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
}

impl<Memory, const PACKS: usize, const LAYERS: usize, Patterns> PhasedEngine
    for SynthEngineWithMemory<Memory, PACKS, LAYERS, Patterns>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
    Patterns: BorrowMut<ProgramPatterns>,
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
