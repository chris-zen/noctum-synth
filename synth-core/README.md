# synth-core

Portable, `no_std` virtual-analog synthesis library for Rust.

## Overview

`synth-core` contains the full sound engine: band-limited oscillators, a choice
of filter models, envelopes, LFOs, and voice management (16 voices by default).

The underlying algorithms are based on *Designing Software Synthesizer Plugins
in C++* by Will C. Pirkle (BLEP/polyBLEP oscillators, filters, envelope
curves, noise generation, and related techniques). They have been adapted to
match the Prophet Rev2 voice architecture and reimplemented in Rust with
SIMD (`wide`), so each [`VoiceBlock`](src/voice/) renders `VOICES_PER_BLOCK`
notes (eight by default; four or one with the `voice-block-4` and
`voice-block-1` features) per sample step. The block size does not depend on the
SIMD width: a block holds as many registers as it needs
(`Vectorised<WideF32, BLOCK_REGISTERS>`).

The public entry point for hosts is [`SynthEngine`](src/engine.rs). Parameter
and performance changes arrive as [`ControlMessage`](src/lib.rs) values; patch
layout and defaults live under [`patch`](src/patch.rs).

## Modules

| Module | Purpose |
|--------|---------|
| [`engine`](src/engine.rs) | Top-level render loop and master volume |
| [`control_clock`](src/control_clock.rs) | Control-rate divisor and tick clock carried in `RenderContext` |
| [`voice`](src/voice/) | Layer engine (polyphony, stealing) and per-block signal chain |
| [`dsp`](src/dsp/) | Generic DSP (oscillators, filter, envelopes, LFOs) |
| [`math::vector`](src/math/vector/) | Logical vectors of a fixed element count over SIMD registers of any width (`Vectorised`); the voice code is written over it, so a voice block's size is independent of the SIMD width |
| [`patch`](src/patch.rs) | Parameter structs and LFO destinations |
| [`param_spec`](src/param_spec.rs) | Parameter registry: key, group, range, unit or choices, description |
| [`sequencer`](src/sequencer/) | Polyphonic and gated sequencers |
| [`midi`](src/midi/) | Prophet Rev2 and Prophet '08 MIDI and SysEx codecs |
| [`noise`](src/dsp/noise.rs) | White (and internal pink) noise |
| [`tuning`](src/tuning.rs) | MIDI note → Hz conversion |

## Oscillator implementations

Reusable oscillator DSP lives in [`dsp::oscillator`](src/dsp/oscillator/),
including analog and sub oscillators, BLEP helpers, and measured-bank playback.
Common types remain re-exported from `dsp`.

A source engine is everything that produces a voice's signal before the
filter. The Rev2 engine ([`voice/source/rev2.rs`](src/voice/source/rev2.rs))
shares pitch, glide, sync, sub, noise, and mixing between two oscillators, and
each oscillator gives one engine feature:

- `engine-analog-rev2` (default): `dsp::AnalogOscillator`, with selectable
  table BLEP and PolyBLEP methods.
- `engine-measured-rev2`: `dsp::MeasuredOscillator`, playing measured,
  pitch-conditioned banks from `dsp::oscillator::measured`. This oscillator
  retains a procedural fallback.

`engine-all` enables both; [`voice/source/mod.rs`](src/voice/source/mod.rs)
holds the compiled engines and the selection.

Oscillator experiments, fitted experimental profiles, the ideal wavetable
reference, comparison metrics, and the model registry live in
[`synth-research`](../synth-research). Research depends on core; core must never
depend on research, including through optional features or dev-dependencies.
Core exposes only production DSP and its normal public source APIs.

### Oscillator control and audio contract

The production oscillators and the Rev2 engine keep requested settings,
applied settings, and audio state together. Their contract is:

1. Parameter setters modify module-local `RequestedParams` and mark the affected
   preparation groups dirty.
2. `update_control(...)` resolves requested values and modulation into
   `AppliedParams`, updating only dirty groups.
3. `render_audio(...)` advances audio state using applied parameters.

Parameter edits take effect on the next explicit control update. Effective pitch
and measured support diagnostics report applied state. Phase resets and hard
sync remain immediate events operating on that state.

```rust
use synth_core::{dsp::AnalogOscillator, math::WideF32};

let mut oscillator = AnalogOscillator::new(48_000.0);
let mut context = synth_core::create_render_context!();
oscillator.set_frequency(WideF32::splat(440.0));
oscillator.update_control(&mut context);
let sample = oscillator.render_audio(&mut context).output;
```

The voice scheduler owns control ticks. Oscillator drift, phase progression,
sync corrections, and measured-table refresh keep their existing sample-based
cadences. The sub oscillator reuses half oscillator 1's effective phase
increment and retains its own phase and prepared square-wave correction.

Controls are resolved once per tick, including simultaneous note pitch and
modulation. The previous intermediate unmodulated pitch update is eliminated;
this produces small differences in pitch-correction transitions around notes
under active pitch modulation. The control-rate regression fixtures record the
new explicit schedule; five scenarios were verified bit-identical to the previous
renderer and two had measured maximum differences below `2.27e-4`. Ten of the
12 glide renders also matched bit-for-bit; the keyboard-off setup coalescing
had maximum differences below `6.79e-6`.

## Example

```rust
use synth_core::prophet_rev2::{FilterParam, ParamId, SynthEngine};

let sample_rate = 44_100.0;
let mut engine = SynthEngine::new(sample_rate);

engine.set_param(ParamId::Filter(FilterParam::Cutoff), 4_000.0); // Hz
engine.note_on(57, 0.9);

let mut interleaved = [0.0f32; 1024];
engine.process_interleaved(&mut interleaved, 2);
```

## Tests and benchmarks

Some integration tests (notably `engine_tests`) construct a large
`SynthEngine` on the stack. Raise the Rust thread stack with
`RUST_MIN_STACK` (at least 16 MiB) or those tests abort with a stack overflow:

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-core
RUST_MIN_STACK=16777216 cargo test -p synth-core --tests
make -C synth-core test-matrix
cargo run --release -p synth-tools --bin voice_block_perf
cargo run --release -p synth-tools --bin filter_perf
```

Official Sequential factory-bank regressions are opt-in integration tests.
They need the gitignored factory `.syx` archives on disk and:

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-core --features official-sysex-fixtures --test official_sysex_fixtures
```

The `synth-core` Makefile sets `RUST_MIN_STACK` and runs a curated feature
matrix (widths × math backends, plus Daisy-like smoke configs) via
`make -C synth-core test-matrix`.

The [`math::vector`](src/math/vector/) tests run in every matrix entry
(`cargo test -p synth-core --lib math::vector`). Its `compile_fail` doctests, which
check that invalid logical sizes are rejected at compile time, run only under
`cargo test -p synth-core --doc` or `cargo test --workspace`; the matrix uses
`--lib --tests`.

## Documentation

```bash
cargo doc --no-deps --open -p synth-core
```
