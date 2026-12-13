# synth-prophet

The Prophet instruments, built on [`synth-core`](../synth-core): the Prophet
Rev2 voice, engine, patch format, MIDI mapping and sequencers, and the Prophet
'08 program importer. `#![no_std]`, like `synth-core`.
*Layer: instruments. See the [workspace map](../docs/src/sdk/workspace.md).*

| Module | Contents |
| --- | --- |
| [`rev2`](src/rev2) | The Prophet Rev2: a sixteen-voice, two-layer subtractive synthesizer. Hosts use `rev2::{SynthEngine, ControlMessage, ParamId, Patch}`. |
| [`prophet_08`](src/prophet_08) | Not an instrument: decodes a Prophet '08 program dump into a Rev2 `Patch`, so it depends on `rev2`. |
| [`program`](src/program.rs) | Glue above both: a program dump is a Rev2 or a Prophet '08 program. |

The Prophet code depends on `synth-core`; `synth-core` cannot name it. A second
instrument would be another crate next to this one (see
[Adding an Instrument](../docs/src/sdk/adding-an-instrument.md)).

## `rev2`

| File | Contents |
|------|----------|
| [`param_id.rs`](src/rev2/param_id.rs), [`param_spec.rs`](src/rev2/param_spec.rs) | Parameter list and registry: key, group, range, unit or choices, description |
| [`patch.rs`](src/rev2/patch.rs), [`program.rs`](src/rev2/program.rs) | `LayerPatch`, the two-layer `Patch`, modulation sources, destinations and matrix |
| [`patch_storage.rs`](src/rev2/patch_storage.rs) | Compact, versioned patch records for non-volatile storage |
| [`units.rs`](src/rev2/units.rs) | Prophet unit conversions (cutoff, envelope times) and SysEx packing |
| [`midi/`](src/rev2/midi) | CC and NRPN codec, program SysEx to and from `Patch` |
| [`sequencer/`](src/rev2/sequencer) | Polyphonic and gated sequencers |
| [`voice/`](src/rev2/voice) | Per-block signal chain: `VoiceDriver`, `VoiceBlock`, modulation, source engines, filter, amplifier, pan, envelopes, LFOs |
| [`layer.rs`](src/rev2/layer.rs) | `LayerEngine`: voice pool, polyphony, stealing, unison |
| [`control.rs`](src/rev2/control.rs) | `ControlMessage` |
| [`engine.rs`](src/rev2/engine.rs) | `SynthEngine`: top-level render loop and master volume |

The public entry point for hosts is
[`rev2::SynthEngine`](src/rev2/engine.rs). Parameter and performance changes
arrive as [`rev2::ControlMessage`](src/rev2/control.rs) values; patch layout and
defaults live in [`rev2::patch`](src/rev2/patch.rs).

## Quick start

```rust
use synth_prophet::rev2::{FilterParam, ParamId, SynthEngine};

let sample_rate = 44_100.0;
let mut engine = SynthEngine::new(sample_rate);

engine.set_param(ParamId::Filter(FilterParam::Cutoff), 4_000.0); // Hz
engine.note_on(57, 0.9);

let mut interleaved = [0.0f32; 1024];
engine.process_interleaved(&mut interleaved, 2);
```

## Cargo features

Most features only forward to the `synth-core` feature of the same name, so a
host chooses its build shape here: `wide-1` to `wide-4`, `wide-8`,
`voice-block-1` to `voice-block-4`, `voice-packs-*`, `filter-*`, `reverb-*`, `fast-math`, `downsampling` and
`oscillator-polyblep`. `synth-core` needs exactly one `wide-*`.

| Feature | Effect |
| --- | --- |
| `engine-analog-rev2` (default) | Compiles the analog oscillator as a source engine of the Rev2 voice |
| `engine-measured-rev2` | Compiles the measured oscillator (turns on `synth-core/measured-oscillator`) |
| `engine-all` | Both engines |
| `reverb-all` (default) | Every reverb the Reverb effect can run (`ControlMessage::SetReverbAlgorithm`); without a `reverb-*` feature only the Schroeder is built |
| `serde` (default) | Serialisation of patches and parameters (also turns on `synth-core/serde`) |
| `profiling` | Render-stage profiling hooks (`synth-core/profiling`); gates `process_interleaved_profiled` |
| `sequencer-benchmark` | Hooks used by `sequencer_runtime_perf` |
| `official-sysex-fixtures` | Opt-in factory-bank regression tests |

At least one engine is required. The engines do not select an instrument: `rev2`
and `prophet_08` are always compiled. The default features are `wide-4`,
`filter-all`, `serde` and `engine-analog-rev2`.

## Tests and benchmarks

Some integration tests construct a large `SynthEngine` on the stack. Raise the
Rust thread stack with `RUST_MIN_STACK` (at least 16 MiB) or they abort with a
stack overflow:

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-prophet
make -C synth-prophet test-matrix
cargo run --release -p synth-tools --bin voice_block_perf
```

The Makefile sets `RUST_MIN_STACK` and runs ten feature configurations (widths
× math backends, Daisy-like smoke configs, polyBLEP and `engine-all`).

Official Sequential factory-bank regressions are opt-in. They need the
gitignored factory `.syx` archives on disk:

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-prophet --features official-sysex-fixtures --test official_sysex_fixtures
```

## Documentation

```bash
cargo doc --no-deps --open -p synth-prophet
```
