# noctum-core

Portable, `no_std` building blocks for virtual-analog synthesizers in Rust.
*Layer: sound parts. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

## Overview

`noctum-core` holds the parts any synthesizer could use: maths, DSP (oscillators,
filters, envelopes, LFOs), effects, an arpeggiator, a step clock and the voice
layout. It names no instrument. Instruments are crates of their own that depend
on it: [`noctum-hesper`](../noctum-hesper) holds Hesper (based on the Prophet Rev2) and the Prophet '08 program importer, [`noctum-selkie`](../noctum-selkie) a mono exciter/resonator synth. Because Cargo does not allow a
dependency cycle, `noctum-core` cannot name an instrument: the compiler enforces
the rule.

The underlying algorithms are based on *Designing Software Synthesizer Plugins
in C++* by Will C. Pirkle (BLEP/polyBLEP oscillators, filters, envelope
curves, noise generation, and related techniques). They were first tuned
against the Prophet Rev2 and are reimplemented in Rust with
SIMD (`wide`), so a voice block renders `VOICES_PER_BLOCK` notes per sample
step: four with `wide-4`, the default, as many as a register has lanes; eight
with `wide-8` and `wide-1`; or what a `voice-block-1` to `voice-block-4` feature
says. A block holds as many registers as it needs
(`Vectorised<WideF32, BLOCK_REGISTERS>`).

A block is the finest share of the voices that a layer can have, so an
instrument has at most one layer for each block.

The mdBook page [Shared Parts](../docs/dev/src/sdk/shared-parts.md)
lists what is not shared yet; [Adding an Instrument](../docs/dev/src/sdk/adding-an-instrument.md)
says what adding an instrument involves.

## Parts

| Module | Offers | Needs |
|--------|--------|-------|
| [`math`](src/math) | Scalar and SIMD maths. [`math::vector`](src/math/vector) gives logical vectors of a fixed element count over SIMD registers of any width (`Vectorised`); the voice code is written over it, so a voice block's size is independent of the SIMD width | nothing |
| [`dsp`](src/dsp) | Oscillators, filter models, envelopes, LFO, exciters ([`dsp::exciter`](src/dsp/exciter)) and the resonators they drive ([`dsp::resonator`](src/dsp/resonator): waveguide string, modal bank, ringing filter pair, comb pair, waveguide tube with a reed), noise ([`noise`](src/dsp/noise.rs)), smoothing, limiter, master output, and effect blocks ([`dsp::effects`](src/dsp/effects): feedback and swept delays, phaser, [reverbs](src/dsp/effects/reverb/mod.rs) (Schroeder, feedback delay network, plate, hall, spring, convolution), ring modulator, saturator, high-pass) that take their settings in samples, milliseconds, hertz and gains | `math`, `profiling`, `tuning` |
| [`arp`](src/arp.rs) | Arpeggiator; owns `ArpMode`, `ArpSustainMode`, `ArpParams` | `pressed_keys`, `step_clock`, `tempo` |
| [`pressed_keys`](src/pressed_keys.rs) | Held keys in press order; owns `KeyMode` | nothing |
| [`tempo`](src/tempo.rs) | `ClockDivision`, `DEFAULT_TEMPO_BPM` | nothing |
| [`step_clock`](src/step_clock.rs) | Step clock for the arpeggiator and sequencers | `tempo` |
| [`sequencer`](src/sequencer) | Patterns of note and parameter rows: model, edits, scales, playback, recording, file format | `tempo` |
| [`voice`](src/voice) | Voice-block size (`VOICES_PER_BLOCK`, `VoicesVecF32`) and per-voice note, gate and fade state; voice pool, note player, and what an engine with layers needs: zones, key routing and the fade around a change | `math`, `dsp`, `fixed_index_list`, `pressed_keys`, `midi` (channels), `control_clock`, `jobs`, `profiling` |
| [`midi::channel`](src/midi/channel.rs) | `MidiChannel`, and `ChannelSet`, the channels a layer listens to | nothing |
| [`midi::clock`](src/midi/clock.rs) | MIDI clock follower and clock modes | nothing |
| [`control`](src/control.rs) | What a host sends any instrument: `ControlMessage`, with numbers instead of an instrument's names | `param`, `voice` (chord memory), `midi` (clock events) |
| [`param`](src/param.rs) | How an instrument numbers and describes its parameters: `ParamIndex`, `ParamSpec`, `ParamTable` | nothing |
| [`control_clock`](src/control_clock.rs) | Control-rate divisor and tick clock carried in `RenderContext` | nothing |
| [`profiling`](src/profiling.rs) | `RenderContext`, render stages, profiling hooks | `control_clock` |
| [`tuning`](src/tuning.rs) | MIDI note → Hz conversion | `math` |
| [`handover`](src/handover.rs) | Large data that a host lends an engine and gets back | nothing |
| [`fixed_index_list`](src/fixed_index_list.rs) | Fixed-capacity index list | nothing |
| [`rate_adapter`](src/rate_adapter.rs) | Full-rate or half-rate rendering | `dsp` |

## Cargo features

The build shapes are chosen through features: `wide-1` to `wide-4` or `wide-8`
(exactly one; `wide-2` and `wide-3` need `fast-math`), `voice-block-1` to
`voice-block-4`, `voice-packs-*`, the `filter-*` models,
the `reverb-*` algorithms of `SelectableReverb`, `fast-math`, `downsampling`, `oscillator-polyblep`, `serde` and `profiling`.
`measured-oscillator` compiles the measured oscillator banks in `dsp`. Which
source engines an instrument compiles is that instrument's own choice; see
[`noctum-hesper`](../noctum-hesper/README.md#cargo-features).

Without `filter-all`, one `filter-*` model is the voice filter. `filter-ota-lite`
can be on beside another one, because `FilterResonator` is built of that model:
the other one then stays the voice filter.

## Oscillator implementations

Reusable oscillator DSP lives in [`dsp::oscillator`](src/dsp/oscillator),
including analog and sub oscillators, BLEP helpers, and measured-bank playback.
Common types remain re-exported from `dsp`.

The oscillators `dsp::AnalogOscillator` (with selectable table BLEP and
PolyBLEP methods; `dsp::DEFAULT_BANDLIMITING_METHOD` follows the
`oscillator-polyblep` feature) and `dsp::MeasuredOscillator` (measured,
pitch-conditioned banks from `dsp::oscillator::measured`, with a procedural
fallback; behind `measured-oscillator`) are the production oscillators. A
source engine is everything that produces a voice's signal before the filter;
the Rev2's is in
[`noctum-hesper`](../noctum-hesper/src/instrument/voice/source/mod.rs).

Oscillator experiments, fitted experimental profiles, the ideal wavetable
reference, comparison metrics, and the model registry live in
[`noctum-research`](../noctum-research). Research depends on core; core must never
depend on research, including through optional features or dev-dependencies.
Core exposes only production DSP and its normal public source APIs.

### Oscillator control and audio contract

The production oscillators and the instruments' engines keep requested settings,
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
use noctum_core::{dsp::AnalogOscillator, math::WideF32};

let mut oscillator = AnalogOscillator::new(48_000.0);
let mut context = noctum_core::create_render_context!();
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
use noctum_core::{dsp::AnalogOscillator, math::WideF32};

let mut oscillator = AnalogOscillator::new(48_000.0);
let mut context = noctum_core::create_render_context!();
oscillator.set_frequency(WideF32::splat(440.0));
oscillator.update_control(&mut context);
let sample = oscillator.render_audio(&mut context).output;
```

For a whole instrument see the quick start in
[`noctum-hesper`](../noctum-hesper/README.md#quick-start).

## Tests and benchmarks

```bash
cargo test -p noctum-core
make -C noctum-core test-matrix
cargo run --release -p noctum-tools --bin filter_perf
```

The `noctum-core` Makefile runs a curated feature matrix (widths × math
backends, plus Daisy-like smoke configs) via `make -C noctum-core test-matrix`.
The instrument tests, which need `RUST_MIN_STACK` of at least 16 MiB, are in
[`noctum-hesper`](../noctum-hesper/README.md#tests-and-benchmarks).

The [`math::vector`](src/math/vector) tests run in every matrix entry
(`cargo test -p noctum-core --lib math::vector`). Its `compile_fail` doctests, which
check that invalid logical sizes are rejected at compile time, run only under
`cargo test -p noctum-core --doc` or `cargo test --workspace`; the matrix uses
`--lib --tests`.

## Documentation

```bash
cargo doc --no-deps --open -p noctum-core
```
