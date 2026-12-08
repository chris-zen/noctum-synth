# synth-core

Portable, `no_std` virtual-analog synthesis library for Rust.

## Overview

`synth-core` holds two kinds of code: parts any synthesizer could use
(maths, DSP, effects, arpeggiator) and instruments built from them. One
instrument is implemented, the Prophet Rev2, with 16 voices by default.

The underlying algorithms are based on *Designing Software Synthesizer Plugins
in C++* by Will C. Pirkle (BLEP/polyBLEP oscillators, filters, envelope
curves, noise generation, and related techniques). They have been adapted to
match the Prophet Rev2 voice architecture and reimplemented in Rust with
SIMD (`wide`), so each [`VoiceBlock`](src/prophet_rev2/voice/) renders
`VOICES_PER_BLOCK` notes (eight by default; four or one with the
`voice-block-4` and `voice-block-1` features) per sample step. The block size
does not depend on the SIMD width: a block holds as many registers as it needs
(`Vectorised<WideF32, BLOCK_REGISTERS>`).

The public entry point for hosts is
[`prophet_rev2::SynthEngine`](src/prophet_rev2/engine.rs). Parameter and
performance changes arrive as
[`prophet_rev2::ControlMessage`](src/prophet_rev2/control.rs) values; patch
layout and defaults live under [`prophet_rev2::patch`](src/prophet_rev2/patch.rs).

Two rules keep the halves apart:

- An instrument module is named after the name on the front panel, in snake
  case, without the maker: `prophet_rev2`, `prophet_08`.
- Generic code never names an instrument. An instrument may use generic code
  and, when its module documentation says so, another instrument.

The mdBook page [Instruments and Shared Parts](../docs/src/sdk/instruments.md)
lists what is not shared yet and what adding an instrument would involve.

## Generic parts

| Module | Offers | Needs |
|--------|--------|-------|
| [`math`](src/math/) | Scalar and SIMD maths. [`math::vector`](src/math/vector/) gives logical vectors of a fixed element count over SIMD registers of any width (`Vectorised`); the voice code is written over it, so a voice block's size is independent of the SIMD width | nothing |
| [`dsp`](src/dsp/) | Oscillators, filter models, envelopes, LFO, noise ([`noise`](src/dsp/noise.rs)), smoothing, limiter | `math`, `profiling`, `tuning` |
| [`effects`](src/effects.rs) | Post-voice effects, one at a time; owns `EffectType` and `EffectParams` | `dsp`, `math`, `profiling`, `tempo`, `tuning` |
| [`arp`](src/arp.rs) (private) | Arpeggiator; owns `ArpMode`, `ArpSustainMode`, `ArpParams` | `pressed_keys`, `step_clock`, `tempo` |
| [`pressed_keys`](src/pressed_keys.rs) (private) | Held keys in press order; owns `KeyMode` | nothing |
| [`tempo`](src/tempo.rs) | `ClockDivision`, `DEFAULT_TEMPO_BPM` | nothing |
| [`step_clock`](src/step_clock.rs) (private) | Step clock for the arpeggiator and sequencers | `tempo` |
| [`voice`](src/voice/) | Voice-block size (`VOICES_PER_BLOCK`, `VoicesVecF32`) and per-voice note, gate and fade state | `math`, `dsp` |
| [`midi::clock`](src/midi/clock.rs) | MIDI clock follower and clock modes | nothing |
| [`midi::program`](src/midi/program.rs) | Glue above the instruments: a program dump is a Rev2 or a Prophet '08 program | `prophet_rev2`, `prophet_08` |
| [`control_clock`](src/control_clock.rs) | Control-rate divisor and tick clock carried in `RenderContext` | nothing |
| [`profiling`](src/profiling.rs) | `RenderContext`, render stages, profiling hooks | `control_clock` |
| [`tuning`](src/tuning.rs) | MIDI note → Hz conversion | `math` |
| [`fixed_index_list`](src/fixed_index_list.rs) | Fixed-capacity index list | nothing |
| [`rate_adapter`](src/rate_adapter.rs) (private) | Half-rate rendering | `dsp` |

## Instruments

### `prophet_rev2`

The Prophet Rev2. Depends on the generic parts only. Its names are re-exported
flat (`synth_core::prophet_rev2::{SynthEngine, ControlMessage, ParamId, Patch}`).

| File | Contents |
|------|----------|
| [`param_id.rs`](src/prophet_rev2/param_id.rs), [`param_spec.rs`](src/prophet_rev2/param_spec.rs) | Parameter list and registry: key, group, range, unit or choices, description |
| [`patch.rs`](src/prophet_rev2/patch.rs), [`program.rs`](src/prophet_rev2/program.rs) | `LayerPatch`, the two-layer `Patch`, modulation sources, destinations and matrix |
| [`patch_storage.rs`](src/prophet_rev2/patch_storage.rs) | Compact, versioned patch records for non-volatile storage |
| [`units.rs`](src/prophet_rev2/units.rs) | Prophet unit conversions (cutoff, envelope times) and SysEx packing |
| [`midi/`](src/prophet_rev2/midi/) | CC and NRPN codec, program SysEx to and from `Patch` |
| [`sequencer/`](src/prophet_rev2/sequencer/) | Polyphonic and gated sequencers |
| [`voice/`](src/prophet_rev2/voice/) | Per-block signal chain: `VoiceDriver`, `VoiceBlock`, modulation, source engines, filter, amplifier, pan, envelopes, LFOs |
| [`layer.rs`](src/prophet_rev2/layer.rs) | `LayerEngine`: voice pool, polyphony, stealing, unison |
| [`control.rs`](src/prophet_rev2/control.rs) | `ControlMessage` |
| [`engine.rs`](src/prophet_rev2/engine.rs) | `SynthEngine`: top-level render loop and master volume |

### `prophet_08`

Not an instrument: the Prophet '08 program importer
([`midi/`](src/prophet_08/midi/)). It decodes a Prophet '08 program dump into
a Rev2 `Patch`, so it depends on `prophet_rev2`.

### Cargo features and instruments

`engine-analog-rev2` and `engine-measured-rev2` choose which source engines
are compiled into the Rev2 voice (see below). They do not select an
instrument, and no feature turns an instrument module on or off:
`prophet_rev2` and `prophet_08` are always compiled.

## Oscillator implementations

Reusable oscillator DSP lives in [`dsp::oscillator`](src/dsp/oscillator/),
including analog and sub oscillators, BLEP helpers, and measured-bank playback.
Common types remain re-exported from `dsp`.

A source engine is everything that produces a voice's signal before the
filter. The Rev2 engine
([`prophet_rev2/voice/source/rev2.rs`](src/prophet_rev2/voice/source/rev2.rs))
shares pitch, glide, sync, sub, noise, and mixing between two oscillators, and
each oscillator gives one engine feature:

- `engine-analog-rev2` (default): `dsp::AnalogOscillator`, with selectable
  table BLEP and PolyBLEP methods.
- `engine-measured-rev2`: `dsp::MeasuredOscillator`, playing measured,
  pitch-conditioned banks from `dsp::oscillator::measured`. This oscillator
  retains a procedural fallback.

`engine-all` enables both;
[`prophet_rev2/voice/source/mod.rs`](src/prophet_rev2/voice/source/mod.rs)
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
