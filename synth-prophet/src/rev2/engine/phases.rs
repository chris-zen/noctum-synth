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
//! 2. **Segments**: the plan is cut at every event frame and at the segment
//!    cap ([`SEGMENT_FRAMES`] unless the host sets another with
//!    [`SynthEngineWithMemory::set_segment_frames`]). At a segment's first
//!    frame the conductor applies that frame's events (voice allocation, note
//!    on and off), so allocation sees the pool exactly as the per-sample
//!    render does: every block rendered up to the frame before, none at the
//!    frame.
//! 3. **Voice jobs** ([`BlockJob`], in parallel): each voice block renders the
//!    segment into its own buffers, with its own copy of the control clock.
//!    A block that falls silent stops; once all have run, the conductor
//!    works out which idle blocks run warm at each frame (the next
//!    allocation's block, which depends on every block's silence), and the
//!    idle blocks then run.
//! 4. **Layer jobs** ([`LayerJob`], in parallel across layers): each layer sums
//!    its blocks in block order and runs its effects.
//! 5. **Finish** (conductor): layer sum, limiter, master volume and the
//!    topology fade, then the rate adapter and interleaving.
//!
//! The output is bit-identical to the per-sample render: every sample sees
//! the same state and every sum keeps its order, whatever the segment cap.
//! [`SerialExecutor`] runs the jobs in order on the calling thread. Any
//! [`JobRunner`] is a [`PhaseExecutor`]: a parallel one (the host crate
//! `synth-parallel`) changes only who runs them.
//!
//! Silence is what makes the voice jobs independent within a segment: a
//! silent lane (no pending note, gate closed, amplifier envelope idle, no
//! audible VCA bias) sounds again only through a note event, which only
//! happens at a segment's start. So once a block is idle it stays idle for
//! the rest of the segment, and the warm block of each frame follows from the
//! silence the sounding blocks record.

use synth_core::{
    VOICES_PER_BLOCK,
    control_clock::ControlClock,
    jobs::{JobRunner, PhasedEngine},
    profiling::{RenderContext, RenderStage},
};

use crate::rev2::{
    EffectModulation,
    layer::{EVENTS_PER_FRAME, LayerEngine, LayerEvent},
    sequencer::model::GATED_TRACK_COUNT,
    voice::{IdleAdvance, PatchModulation, PerformanceModulation, VoiceBlock},
};

use super::{MIX_BUS_GAIN, SynthEngineWithMemory, output_sample};

/// Runs every job in order on the calling thread.
pub use synth_core::jobs::SerialJobs as SerialExecutor;

/// Frames one plan covers at most. A longer host buffer is rendered as
/// several plans; the output does not depend on this length.
pub const PLAN_FRAMES: usize = 512;
/// Frames one segment covers at most, unless the host sets another cap.
pub const SEGMENT_FRAMES: usize = 128;
/// The highest segment cap: the size of the per-block buffers. A segment never
/// spans two plans, so a longer one could not happen.
pub const MAX_SEGMENT_FRAMES: usize = PLAN_FRAMES;
/// Events one plan holds. A plan stops early rather than drop one.
const PLANNED_EVENTS: usize = 64;
const ALL_LANES: u8 = ((1u16 << VOICES_PER_BLOCK) - 1) as u8;
const NO_NOTE: u8 = u8::MAX;
const NO_BLOCK: u8 = u8::MAX;

const _LANES_FIT_A_MASK: () = assert!(VOICES_PER_BLOCK <= 8, "lane masks are one byte");

/// A run of frames between two event frames, counted from the plan's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: usize,
    pub frames: usize,
}

/// Runs the jobs of a segment. The engine plans, applies events and finishes
/// on the calling thread; an executor only decides who runs the jobs.
///
/// Every job of a slice must run exactly once before the method returns, in
/// any order and on any thread: the jobs of one call touch disjoint state.
/// `ctx` belongs to the calling thread; a job run elsewhere gets a context
/// of that thread (its control clock is set by the job).
///
/// Every [`JobRunner`] is one; implement that trait, not this one.
pub trait PhaseExecutor {
    fn run_block_jobs(&mut self, jobs: &mut [BlockJob<'_>], ctx: &mut RenderContext<'_>);

    fn run_layer_jobs<const PACKS: usize>(
        &mut self,
        jobs: &mut [LayerJob<'_, PACKS>],
        ctx: &mut RenderContext<'_>,
    );
}

impl<R: JobRunner> PhaseExecutor for R {
    #[inline(always)]
    fn run_block_jobs(&mut self, jobs: &mut [BlockJob<'_>], ctx: &mut RenderContext<'_>) {
        self.run_jobs(jobs, BlockJob::run, ctx);
    }

    #[inline(always)]
    fn run_layer_jobs<const PACKS: usize>(
        &mut self,
        jobs: &mut [LayerJob<'_, PACKS>],
        ctx: &mut RenderContext<'_>,
    ) {
        self.run_jobs(jobs, LayerJob::run, ctx);
    }
}

/// One voice block over one segment.
pub struct BlockJob<'a> {
    block: &'a mut VoiceBlock,
    buffer: &'a mut BlockBuffer,
    modulation: &'a PatchModulation,
    performance: PerformanceModulation,
    /// The gated outputs of each frame of the segment.
    sequence: &'a [[f32; GATED_TRACK_COUNT]],
    clock: ControlClock,
    pass: Pass<'a>,
}

#[derive(Clone, Copy)]
enum Pass<'a> {
    /// The frames the block sounds, up to the first frame it is idle.
    Sounding,
    /// The rest of the segment, idle.
    Idle {
        /// The warm block of the region at each frame of the segment.
        warm_blocks: &'a [u8],
        region_index: u8,
        unison_warm: bool,
    },
}

impl BlockJob<'_> {
    pub fn run(&mut self, ctx: &mut RenderContext<'_>) {
        match self.pass {
            Pass::Sounding => self.render_sounding(ctx),
            Pass::Idle {
                warm_blocks,
                region_index,
                unison_warm,
            } => self.render_idle(warm_blocks, region_index, unison_warm, ctx),
        }
    }

    fn render_sounding(&mut self, ctx: &mut RenderContext<'_>) {
        let mut clock = self.clock;
        for frame in 0..self.sequence.len() {
            let silent = silent_lanes(self.block);
            self.buffer.silent[frame] = silent;
            if silent == ALL_LANES {
                self.buffer.idle_from = frame;
                self.buffer.idle_clock = clock;
                return;
            }
            self.render_frame(frame, clock, ctx);
            clock.advance();
        }
        self.buffer.idle_from = self.sequence.len();
        self.buffer.idle_clock = clock;
    }

    fn render_idle(
        &mut self,
        warm_blocks: &[u8],
        region_index: u8,
        unison_warm: bool,
        ctx: &mut RenderContext<'_>,
    ) {
        let mut clock = self.buffer.idle_clock;
        for frame in self.buffer.idle_from..self.sequence.len() {
            if silent_lanes(self.block) != ALL_LANES {
                // Only a note event wakes a silent lane; the warm blocks of
                // later frames were worked out on that assumption.
                debug_assert!(false, "an idle block sounded without an event");
                self.render_frame(frame, clock, ctx);
            } else {
                ctx.set_control_clock(clock);
                let mode = if unison_warm || warm_blocks[frame] == region_index {
                    IdleAdvance::Warm
                } else {
                    IdleAdvance::Cold
                };
                let performance = self.performance_at(frame);
                self.block
                    .advance_idle(mode, performance, self.modulation, ctx);
                self.buffer.sounding[frame] = false;
            }
            clock.advance();
        }
    }

    fn render_frame(&mut self, frame: usize, clock: ControlClock, ctx: &mut RenderContext<'_>) {
        ctx.set_control_clock(clock);
        let performance = self.performance_at(frame);
        let (left, right) = self.block.next(performance, self.modulation, ctx);
        let (effects, lanes) = self.block.effect_modulation();
        let mut lowest_note = NO_NOTE;
        self.block
            .for_each_active_note(|note| lowest_note = lowest_note.min(note));
        let buffer = &mut *self.buffer;
        buffer.left[frame] = left;
        buffer.right[frame] = right;
        buffer.effects[frame] = effects;
        buffer.lanes[frame] = lanes as u8;
        buffer.lowest_note[frame] = lowest_note;
        buffer.sounding[frame] = true;
    }

    fn performance_at(&self, frame: usize) -> PerformanceModulation {
        PerformanceModulation {
            sequence: self.sequence[frame],
            ..self.performance
        }
    }
}

/// One layer's block sum and effects over one segment.
pub struct LayerJob<'a, const PACKS: usize> {
    layer: &'a mut LayerEngine<PACKS>,
    /// The buffers of the layer's blocks, in block order.
    blocks: &'a [BlockBuffer],
    memory: &'a mut [f32],
    output: &'a mut [(f32, f32)],
    clock: ControlClock,
}

impl<const PACKS: usize> LayerJob<'_, PACKS> {
    pub fn run(&mut self, ctx: &mut RenderContext<'_>) {
        let mut clock = self.clock;
        for frame in 0..self.output.len() {
            ctx.set_control_clock(clock);
            let mut left = 0.0f32;
            let mut right = 0.0f32;
            let mut effects = EffectModulation::default();
            let mut lanes = 0;
            let mut lowest_note = NO_NOTE;
            for buffer in self.blocks {
                if !buffer.sounding[frame] {
                    continue;
                }
                left += buffer.left[frame];
                right += buffer.right[frame];
                effects.add(buffer.effects[frame]);
                lanes += usize::from(buffer.lanes[frame]);
                lowest_note = lowest_note.min(buffer.lowest_note[frame]);
            }
            self.layer.set_effect_modulation(effects, lanes);
            let effect_modulation = self.layer.effect_modulation();
            let lowest_active_note = (lowest_note != NO_NOTE).then_some(lowest_note);
            synth_core::profiler_begin!(ctx, RenderStage::Effects);
            let left = left * MIX_BUS_GAIN;
            let right = right * MIX_BUS_GAIN;
            let (effects, program_volume) = self.layer.effects_and_volume();
            let (left, right) = effects.next(
                left,
                right,
                self.memory,
                effect_modulation,
                lowest_active_note,
                ctx,
            );
            synth_core::profiler_end!(ctx, RenderStage::Effects);
            self.output[frame] = (left * program_volume, right * program_volume);
            clock.advance();
        }
    }
}

/// What a voice block rendered over a segment, per frame.
pub struct BlockBuffer {
    left: [f32; MAX_SEGMENT_FRAMES],
    right: [f32; MAX_SEGMENT_FRAMES],
    effects: [EffectModulation; MAX_SEGMENT_FRAMES],
    lanes: [u8; MAX_SEGMENT_FRAMES],
    lowest_note: [u8; MAX_SEGMENT_FRAMES],
    /// Lanes silent before the frame, up to `idle_from`.
    silent: [u8; MAX_SEGMENT_FRAMES],
    /// Rendered with its voices; otherwise idle and left out of the sum.
    sounding: [bool; MAX_SEGMENT_FRAMES],
    /// First frame the block is idle (all lanes silent).
    idle_from: usize,
    idle_clock: ControlClock,
}

impl BlockBuffer {
    const fn new() -> Self {
        Self {
            left: [0.0; MAX_SEGMENT_FRAMES],
            right: [0.0; MAX_SEGMENT_FRAMES],
            effects: [EffectModulation {
                mix: 0.0,
                param1: 0.0,
                param2: 0.0,
            }; MAX_SEGMENT_FRAMES],
            lanes: [0; MAX_SEGMENT_FRAMES],
            lowest_note: [NO_NOTE; MAX_SEGMENT_FRAMES],
            silent: [0; MAX_SEGMENT_FRAMES],
            sounding: [false; MAX_SEGMENT_FRAMES],
            idle_from: 0,
            idle_clock: ControlClock::every_sample(),
        }
    }

    fn silent_before(&self, frame: usize) -> u8 {
        if frame >= self.idle_from {
            ALL_LANES
        } else {
            self.silent[frame]
        }
    }
}

/// The engine's state for rendering in phases: the plan and every buffer,
/// sized at construction.
pub(crate) struct RenderPhases<const PACKS: usize, const LAYERS: usize> {
    plan: PeriodPlan<LAYERS>,
    /// Frames one segment covers at most, 1 to [`MAX_SEGMENT_FRAMES`].
    segment_frames: usize,
    blocks: [BlockBuffer; PACKS],
    /// For each layer, the warm block of its region at each segment frame.
    warm_blocks: [[u8; MAX_SEGMENT_FRAMES]; LAYERS],
    layer_output: [[(f32, f32); MAX_SEGMENT_FRAMES]; LAYERS],
    /// The plan's frames at the internal rate, before the rate adapter.
    output: [(f32, f32); PLAN_FRAMES],
}

impl<const PACKS: usize, const LAYERS: usize> RenderPhases<PACKS, LAYERS> {
    pub(crate) const fn new() -> Self {
        Self {
            plan: PeriodPlan::new(),
            segment_frames: SEGMENT_FRAMES,
            blocks: [const { BlockBuffer::new() }; PACKS],
            warm_blocks: [[NO_BLOCK; MAX_SEGMENT_FRAMES]; LAYERS],
            layer_output: [[(0.0, 0.0); MAX_SEGMENT_FRAMES]; LAYERS],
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
    /// Sets how many frames one segment covers at most, clamped to 1 to
    /// [`MAX_SEGMENT_FRAMES`]; the default is [`SEGMENT_FRAMES`]. A shorter
    /// segment means more meetings of the threads per period and smaller
    /// buffers to touch; the output is the same for every value.
    pub fn set_segment_frames(&mut self, frames: usize) {
        self.phases.segment_frames = frames.clamp(1, MAX_SEGMENT_FRAMES);
    }

    /// The segment cap set by [`Self::set_segment_frames`].
    pub fn segment_frames(&self) -> usize {
        self.phases.segment_frames
    }

    /// Renders `buffer` (whole frames of `channels` samples) in phases, the
    /// jobs run by `executor`, and silences what is left after them.
    pub(super) fn render_phased(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        ctx: &mut RenderContext<'_>,
        executor: &mut impl PhaseExecutor,
    ) {
        let whole = buffer.len() / channels * channels;
        let (frames, remainder) = buffer.split_at_mut(whole);
        for chunk in frames.chunks_mut(PLAN_FRAMES * channels) {
            let internal = self.internal_frames(chunk.len() / channels);
            self.render_internal(internal, ctx, executor);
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
        executor: &mut impl PhaseExecutor,
    ) {
        self.has_rendered_audio |= frames > 0;
        let mut done = 0;
        while done < frames {
            let planned = self.plan_period(frames - done);
            while let Some(segment) = self.begin_segment() {
                self.render_segment(segment, done, ctx, executor);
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
        let end = next_event
            .min(plan.live)
            .min(start + self.phases.segment_frames);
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
        executor: &mut impl PhaseExecutor,
    ) {
        let mut jobs = self.block_jobs(segment, false);
        executor.run_block_jobs(&mut jobs, ctx);
        drop(jobs);
        if self.resolve_idle(segment) {
            let mut jobs = self.block_jobs(segment, true);
            executor.run_block_jobs(&mut jobs, ctx);
        }
        let mut jobs = self.layer_jobs(segment);
        executor.run_layer_jobs(&mut jobs, ctx);
        drop(jobs);
        self.finish_segment(segment, output_offset, ctx);
    }

    /// The voice jobs of a segment: every block of a rendered layer for the
    /// sounding pass, the blocks with idle frames for the idle pass.
    fn block_jobs(&mut self, segment: Segment, idle: bool) -> heapless::Vec<BlockJob<'_>, PACKS> {
        let rendered = self.rendered_layers();
        let clock = self.control_clock;
        let frames = segment.start..segment.start + segment.frames;
        let RenderPhases {
            plan,
            blocks: buffers,
            warm_blocks,
            ..
        } = &mut self.phases;
        let mut jobs = heapless::Vec::new();
        let blocks = self
            .voice_pool
            .blocks_mut()
            .iter_mut()
            .zip(buffers.iter_mut());
        for (pool_index, (block, buffer)) in blocks.enumerate() {
            let Some((index, layer)) = self.layers.iter().enumerate().find(|(index, layer)| {
                rendered & (1 << index) != 0 && layer.region().contains_pack(pool_index)
            }) else {
                continue;
            };
            let region_index = pool_index - layer.region().start_pack();
            let pass = if !idle {
                Pass::Sounding
            } else if buffer.idle_from < segment.frames {
                Pass::Idle {
                    warm_blocks: &warm_blocks[index][..segment.frames],
                    region_index: region_index as u8,
                    unison_warm: region_index < layer.unison_warm_blocks(),
                }
            } else {
                continue;
            };
            let job = BlockJob {
                block,
                buffer,
                modulation: layer.modulation(),
                performance: layer.performance(),
                sequence: &plan.sequence[index][frames.clone()],
                clock,
                pass,
            };
            if jobs.push(job).is_err() {
                unreachable!("one job per block");
            }
        }
        jobs
    }

    /// Between the voice passes (conductor): for each frame at which a block
    /// is idle, the block the next allocation would take, which runs warm.
    /// Returns whether any block has idle frames.
    fn resolve_idle(&mut self, segment: Segment) -> bool {
        let rendered = self.rendered_layers();
        let mut any_idle = false;
        for (index, layer) in self.layers.iter().enumerate() {
            if rendered & (1 << index) == 0 {
                continue;
            }
            let region = layer.region();
            let buffers =
                &self.phases.blocks[region.start_pack()..region.start_pack() + region.pack_count()];
            let first_idle = buffers
                .iter()
                .map(|buffer| buffer.idle_from)
                .min()
                .unwrap_or(segment.frames);
            if first_idle >= segment.frames {
                continue;
            }
            any_idle = true;
            let warm_blocks = &mut self.phases.warm_blocks[index][..segment.frames];
            for (frame, warm_block) in warm_blocks.iter_mut().enumerate().skip(first_idle) {
                let warm = layer.warm_poly_block(|block| buffers[block].silent_before(frame));
                *warm_block = warm.map_or(NO_BLOCK, |block| block as u8);
            }
        }
        any_idle
    }

    /// The layer jobs of a segment, one per rendered layer.
    fn layer_jobs(&mut self, segment: Segment) -> heapless::Vec<LayerJob<'_, PACKS>, LAYERS> {
        let rendered = self.rendered_layers();
        let clock = self.control_clock;
        let memory = self.effects_memory.as_mut();
        let half = memory.len() / LAYERS;
        let mut memories = memory.chunks_exact_mut(half);
        let RenderPhases {
            blocks,
            layer_output,
            ..
        } = &mut self.phases;
        let mut jobs = heapless::Vec::new();
        for ((index, layer), output) in self.layers.iter_mut().enumerate().zip(layer_output) {
            let memory = memories.next().unwrap_or_default();
            if rendered & (1 << index) == 0 {
                continue;
            }
            let region = layer.region();
            let job = LayerJob {
                blocks: &blocks[region.start_pack()..region.start_pack() + region.pack_count()],
                layer,
                memory,
                output: &mut output[..segment.frames],
                clock,
            };
            if jobs.push(job).is_err() {
                unreachable!("one job per layer");
            }
        }
        jobs
    }

    /// Phase 5 (conductor): sums the layers, then limiter, master volume and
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
    use crate::rev2::engine::phases::{BlockJob, LayerJob};

    #[test]
    fn jobs_can_move_to_other_threads() {
        fn send<T: Send>() {}
        send::<BlockJob<'_>>();
        send::<LayerJob<'_, 2>>();
    }
}
