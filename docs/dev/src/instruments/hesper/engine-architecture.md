# Prophet Rev2: Engine Architecture

This page describes implementation ownership and data flow. It is intentionally
separate from the Synthesizer guide, where the same signal path is explained in
musical terms.

The engine described here is the Prophet Rev2 in `noctum_hesper::instrument`:
`SynthEngine`, `LayerEngine`, `VoicePool`, `VoiceBlock`, `VoiceDriver` and the
shaper types all live there. The voice-block size (`VOICES_PER_BLOCK`,
`BLOCK_REGISTERS`), the DSP it runs and `RenderContext` are shared parts
in `noctum-core`, outside the instrument crate; see
[Shared Parts](../../sdk/shared-parts.md).

`SynthEngine` owns the physical `VoicePool`, effects memory, MIDI clock, rate
adapter, and output limiter. A `LayerEngine` owns logical allocation, held-note,
patch modulation, arpeggiator, effect state, tempo, division, and program-volume
state. A two-layer desktop engine partitions one physical pool between logical
layers in Stack/Split and assigns the whole pool to the selected layer in
Normal. Micro 4 and Micro 6 do the same with their two voice blocks and two
effects regions (`layers-2`). A one-layer engine (Micro 1) stores both layers
but assigns its pool and one effects region to only the selected layer.

The [patterns](../../../guide/instruments/hesper/sequencers.html#patterns) of a program are not in the engine or in
the `Patch`. The engine holds a reference to memory of the host, one
`ProgramPatterns` for both layers, and passes each layer its own `PatternBank` on
every frame.

```mermaid
flowchart TD
    Host["Host control queue"]
    Control["ControlMessage"]
    Engine["SynthEngine"]
    Layer["LayerEngine"]
    Pool["VoicePool"]
    Blocks["4 VoiceBlocks x 4 voices"]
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

The engine has 16 voices. They are implemented as four `VoiceBlock` instances of
`VOICES_PER_BLOCK` = 4 voices each (the Micro builds have one-voice blocks,
selected with the `voice-block-1` feature: one on the Micro 1, three, four or six
on the others). A
block holds its voices in `BLOCK_REGISTERS` SIMD registers. With `wide-4`, the
default, that is one `f32x4`; `wide-8` and `wide-1` builds have eight voices a
block, one `f32x8` or eight scalar registers. A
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
time by the `noctum-hesper` feature `render-phases`.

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
    Finish["4. Finish (conductor): layer sum, limiter, master volume, fade"]
    Out["Rate adapter, interleaving"]

    subgraph Chains["3. Chains, slice by slice (any thread)"]
        Voices["Each voice block: the frames it sounds"]
        Idle["Idle blocks: which one runs warm, per frame"]
        Effects["Each layer: block sum in block order, effects"]
        Voices -->|"every block of the layer, same slice"| Idle
        Voices -->|"every block of the layer, same slice"| Effects
    end

    Plan --> Seg --> Chains --> Finish
    Finish -->|"next segment"| Seg
    Finish --> Out
```

1. **Plan.** The pattern and the arpeggiator read only their own state, the held keys and the patch; none of them reads
   a voice (`LayerEngine::plan_frame` takes no voice pool, so the compiler
   checks it). Held keys and the patch change only through control messages,
   which a host applies between periods. So the plan runs them ahead and
   records each event with its frame, and the values of a pattern's parameter rows at the frames where
   they change. The per-sample render steps the sequencers the same way
   (`layer/sequencers.rs`) and applies a frame's events at once. Only a change to
   another pattern needs the voices, for the parameters its rows move. A plan
   ends before that frame, and the next one starts with the change.
2. **Segments.** The plan is cut at every event frame. Applying an event
   allocates voices and starts or ends notes, which reads the pool, so it
   happens at the segment's first frame, when every block has rendered exactly
   the frames before it. Events stay on their sample; nothing is quantised.
3. **Chains.** A segment is divided into equal slices of at most 32 frames
   (`SLICE_FRAMES`) unless the host sets another cap, from 1 to 512
   (`set_slice_frames`). Every voice block, and every layer's effects, is a
   chain that goes through the slices in order, with its own copy of the
   control clock, so control-rate modulation ticks on the same frames. The
   chains run side by side, and wait for each other only here:
   - *Voice blocks* wait for nothing while they sound. A silent lane sounds
     again only through a note event, which only happens at a segment's start,
     so an idle block stays idle to the end of the segment. Which idle block
     runs warm (the block of the next allocation) depends on every block's
     silence, so the idle frames of a slice wait for the sounding frames of
     that slice from every block of the layer.
   - *Effects* wait for the slice from every block of the layer. They sum the
     blocks in block order, average their effect modulation and run the
     effects, into the layer's own half of the effects memory.
4. **Finish.** The layers are summed (A, then B), then the limiter, master
   volume and topology fade, frame by frame. The rate adapter and interleaving
   follow.

The output is bit-identical to the per-sample render, for every period length:
each sample sees the same state and every sum keeps its order. The golden
renders in `noctum-hesper/tests/render_golden.rs` and the factory corpus in
`tests/official_sysex_fixtures/render_golden.rs` check it for each build shape.

The engine plans, applies events and finishes; a `noctum_core::jobs::JobRunner`
runs the chains. `process_interleaved` uses `SerialExecutor`, which takes a
step of each chain in turn on the calling thread. `process_interleaved_with`
takes any runner: only who runs the steps changes, not the output. The engine is
a `noctum_core::jobs::PhasedEngine`, so a host crate can run it without naming the
instrument. [`noctum-parallel`](../../../../../noctum-parallel) is that crate: a
worker pool and a `ParallelEngine` that derefs to the engine for control calls
and renders with the pool. Its output is checked against the same golden
checksums, on 1 to 4 threads and with slice caps of 16 to 512 frames (the
`parallel_*` tests of both golden files).

Slices are what the threads share. A thread that finishes a step takes the chain
that is furthest behind, so four equal voice blocks keep three threads busy
(whole blocks would go two, one and one, no faster than two threads), and the
effects of one slice run beside the voices of the next. A voice block costs
about the same with one voice as with all its lanes in use, so voices fill a
block before they open the next one, also when threads are idle: spreading a
chord over more blocks adds work and shortens nothing.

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
desktop configuration. The [desktop crates](../../sdk/workspace.md) own those concerns. This boundary is the
reason hosts can use the same control protocol and DSP engine across different
software runtimes, and it is the intended starting point for future hardware
work.
