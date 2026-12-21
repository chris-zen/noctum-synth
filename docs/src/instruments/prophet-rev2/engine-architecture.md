# Prophet Rev2: Engine Architecture

This page describes implementation ownership and data flow. It is intentionally
separate from the Synthesizer guide, where the same signal path is explained in
musical terms.

The engine described here is the Prophet Rev2 in `synth_prophet::rev2`:
`SynthEngine`, `LayerEngine`, `VoicePool`, `VoiceBlock`, `VoiceDriver` and the
shaper types all live there. The voice-block size (`VOICES_PER_BLOCK`,
`BLOCK_REGISTERS`), the DSP it runs and `RenderContext` are shared parts
in `synth-core`, outside the instrument crate; see
[Shared Parts](../../sdk/shared-parts.md).

`SynthEngine` owns the physical `VoicePool`, effects memory, MIDI clock, rate
adapter, and output limiter. A `LayerEngine` owns logical allocation, held-note,
patch modulation, arpeggiator, effect state, tempo, division, and program-volume
state. A two-layer desktop engine partitions one physical pool between logical
layers in Stack/Split and assigns the whole pool to the selected layer in
Normal. Micro 4 and Micro 6 do the same with their two voice blocks and two
effects regions (`layers-2`). A one-layer engine (Micro 1) stores both layers
but assigns its pool and one effects region to only the selected layer.

```mermaid
flowchart TD
    Host["Host control queue"]
    Control["ControlMessage"]
    Engine["SynthEngine"]
    Layer["LayerEngine"]
    Pool["VoicePool"]
    Blocks["2 VoiceBlocks x 8 voices"]
    Sum["Stereo voice sum"]
    FX["Effects"]
    Output["Interleaved host buffer"]

    Host --> Control
    Control --> Engine
    Engine --> Layer
    Engine --> Pool
    Layer --> Pool
    Pool --> Blocks
    Blocks --> Sum
    Sum --> FX
    FX --> Output
```

## Voice layout

The engine has 16 voices. They are implemented as two `VoiceBlock` instances of
`VOICES_PER_BLOCK` = 8 voices each (the Micro builds have one-voice blocks,
selected with the `voice-block-1` feature: one on the Micro 1, three, four or six
on the others). A
block holds its voices in `BLOCK_REGISTERS` SIMD registers, so its size does not
depend on the register width: eight voices are two `f32x4` registers with
`wide-4`, one `f32x8` with `wide-8` and eight scalar registers with `wide-1`. A
voice carries its own note, velocity, gate, envelopes, LFO outputs, and filter
state. Patch parameters are shared across the voices in a block.

```mermaid
flowchart TD
    Layer["LayerEngine: allocation and patch state"]
    Pool["VoicePool: 16 physical voices"]
    B0["VoiceBlock 0: voices 0-7"]
    B1["VoiceBlock 1: voices 8-15"]
    Mix["Stereo mix"]

    Layer --> Pool
    Pool --> B0
    Pool --> B1
    B0 --> Mix
    B1 --> Mix
```

## Rendering a period

`process_interleaved` renders a host buffer in one of two ways, chosen at build
time by the `synth-prophet` feature `render-phases`.

**Per sample** (no `render-phases`; the Daisy builds): each frame runs the whole
graph. Each layer advances its sequencers and applies their notes, renders each
of its voice blocks for one sample, and runs its effects; then the limiter and
master volume. This is the smallest build, and the Daisy builds keep it.

**In phases** (`render-phases`, a default feature; the desktop and the Mini):
the same work, cut so that the expensive parts can run on several threads.

```mermaid
flowchart TD
    Plan["1. Plan (conductor): sequencers run ahead up to 512 frames, no voices"]
    Seg["2. Segment start (conductor): apply this frame's events to the pool"]
    Voices["3. Voice jobs: each block renders the segment into its buffers"]
    Idle["Conductor: which idle block runs warm, per frame"]
    IdleJobs["Idle voice jobs"]
    Layers["4. Layer jobs: block sum in block order, layer effects"]
    Finish["5. Finish (conductor): layer sum, limiter, master volume, fade"]
    Out["Rate adapter, interleaving"]

    Plan --> Seg --> Voices --> Idle --> IdleJobs --> Layers --> Finish
    Finish -->|"next segment"| Seg
    Finish --> Out
```

1. **Plan.** The polyphonic sequencer, the gated sequencer and the arpeggiator
   read only their own state, the held keys and the patch; none of them reads
   a voice (`LayerEngine::plan_frame` takes no voice pool, so the compiler
   checks it). Held keys and the patch change only through control messages,
   which a host applies between periods. So the plan runs them ahead and
   records each event with its frame, and the gated outputs (slew included)
   of every frame. The per-sample render steps the sequencers the same way
   (`layer/sequencers.rs`) and applies a frame's events at once.
2. **Segments.** The plan is cut at every event frame and at the segment cap:
   128 frames (`SEGMENT_FRAMES`) unless the host sets another, from 1 to 512
   (`set_segment_frames`; the buffers hold `MAX_SEGMENT_FRAMES`). Applying an event allocates voices and starts or ends
   notes, which reads the pool, so it happens at the segment's first frame,
   when every block has rendered exactly the frames before it. Events stay on
   their sample; nothing is quantised.
3. **Voice jobs.** Each voice block renders the segment into its own buffers:
   stereo, the effect modulation and its lowest note per frame, with its own
   copy of the control clock, so control-rate modulation ticks on the same
   frames. A block stops when all its lanes are silent. A silent lane sounds
   again only through a note event, which only happens at a segment's start,
   so an idle block stays idle to the end of the segment. Which idle block runs
   warm (the block of the next allocation) depends on every block's silence,
   so the conductor works it out once the sounding blocks have run, and the
   idle blocks run after it.
4. **Layer jobs.** Each layer sums its blocks in block order, averages their
   effect modulation and runs its effects, into its own half of the effects
   memory: the two layers are independent.
5. **Finish.** The layers are summed (A, then B), then the limiter, master
   volume and topology fade, frame by frame. The rate adapter and interleaving
   follow.

The output is bit-identical to the per-sample render, for every period length:
each sample sees the same state and every sum keeps its order. The golden
renders in `synth-prophet/tests/render_golden.rs` and the factory corpus in
`tests/official_sysex_fixtures/render_golden.rs` check it for each build shape.

The engine plans, applies events and finishes; an executor runs the jobs.
`process_interleaved` uses `SerialExecutor`, which runs them in order on the
calling thread. `process_interleaved_with` takes any `PhaseExecutor`: the jobs
of one call touch disjoint state and are `Send`, so an executor may run them on
other threads, in any order. Only who runs them changes, not the output.

Every `synth_core::jobs::JobRunner` is a `PhaseExecutor`, and the engine is a
`synth_core::jobs::PhasedEngine`, so a host crate can run the jobs without
naming the instrument. [`synth-parallel`](../../../../synth-parallel) is that
crate: a worker pool and a `ParallelEngine` that derefs to the engine for
control calls and renders with the pool. Its output is checked against the
same golden checksums, on 1 to 4 threads and with segment caps of 32 to 512
frames (the `parallel_*` tests of both golden files).

## Control rate and the voice split

Modulation and audio run at different rates. `SynthEngine::set_control_divisor`
sets a divisor `n`: a control tick happens on the first sample of every group of
`n` samples at the internal DSP rate, and `RenderContext::control_tick` reports
it to every stage. Divisor `1` runs modulation every sample and is bit-identical
to a design without a control rate.

A voice has three parts:

- **Modulation**: `KeyboardPitch` (note, glide, keyboard tracking), `VoiceEnvelopes`
  (filter and amp), the aux envelope, and the LFOs. Glide and key tracking live
  here, so the absolute glided pitch is a modulation signal.
- **Oscillators**: base oscillator parameters combined with the modulation
  deltas and the keyboard pitch.
- **Shaper**: `ShaperController` holds filter, amp, and pan base parameters and
  resolves them with the modulation signals into `ShaperControls`. `ShaperStage`
  is the emulated filter, DC blocker, VCA, and pan.

`VoiceDriver` runs the first two parts plus `ShaperController`. `VoiceBlock` is a
`VoiceDriver` feeding a `ShaperStage`. On a tick, `VoiceDriver::update_control`
advances pitch, envelopes, and LFOs, evaluates modulation routes, applies
oscillator changes, and resolves the shaper controls. Between ticks every
control value is held, and `VoiceDriver::render_source` only produces
oscillator samples.

```mermaid
flowchart LR
    Tick["control tick"] --> Update["VoiceDriver::update_control"]
    Update --> Osc["SourceEngineSlot::update_control"]
    Update --> Drive["ShaperController::resolve (held)"]
    Drive --> Frame["VoiceDriver::shaper_controls: ShaperControls"]
    Osc --> Render["VoiceDriver::render_source (every sample)"]
    Drive --> Render
    Render --> Stage["ShaperStage: filter, DC, VCA, pan"]
```

`ShaperControls` carries one value per voice of a block for filter cutoff, filter resonance,
VCA gain, and pan. It is what a DAC task consumes on hardware, where the
real filter and VCA replace `ShaperStage`. Firmware builds a `VoiceDriver`
directly, calls `next_source` per sample for the oscillator output, and reads
`shaper_controls` after each tick. The desktop harness keeps `ShaperStage` as
the emulated path. `audio_mod`, which feeds oscillator 1 into the cutoff, is
audio-rate by nature and exists only in the emulation.

The default filter model reuses its coefficients while the resolved controls
are unchanged, so a larger divisor reduces filter coefficient updates as well as
modulation work.

## Portability boundary

The core library does not depend on `std`, CPAL, egui, MIDI enumeration, or
desktop configuration. `synth-desktop-prophet-rev2` owns those concerns. This boundary is the
reason hosts can use the same control protocol and DSP engine across different
software runtimes, and it is the intended starting point for future hardware
work.
