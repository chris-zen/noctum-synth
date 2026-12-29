# noctum-hesper

Noctum Hesper, a polysynth based on the Prophet Rev2's architecture, built on
[`noctum-core`](../noctum-core): its voice, engine, patch format, MIDI mapping and sequencers, and the Prophet
'08 program importer. `#![no_std]`, like `noctum-core`.
*Layer: instruments. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

| Module | Contents |
| --- | --- |
| [`instrument`](src/instrument) | Hesper: a sixteen-voice, two-layer subtractive synthesizer. Hosts use `instrument::{Synth, ControlMessage, ParamId, Patch}`. |
| [`prophet_08`](src/prophet_08) | Not an instrument: decodes a Prophet '08 program dump into a Hesper `Patch`, so it depends on `instrument`. |
| [`program`](src/program.rs) | Glue above both: a program dump is a Rev2 or a Prophet '08 program. |

The Prophet code depends on `noctum-core`; `noctum-core` cannot name it. A second
instrument would be another crate next to this one (see
[Adding an Instrument](../docs/dev/src/sdk/adding-an-instrument.md)).

## `rev2`

| File | Contents |
|------|----------|
| [`param_id.rs`](src/instrument/param_id.rs), [`param_spec.rs`](src/instrument/param_spec.rs) | Parameter list and registry (a `noctum_core::param::ParamTable`): number, key, label, group, range, unit or choices, description |
| [`patch.rs`](src/instrument/patch.rs), [`program.rs`](src/instrument/program.rs) | `LayerPatch`, the two-layer `Patch`, `Program` with patterns, `StoredProgram` with a Rev2's sequences, modulation sources, destinations and matrix |
| [`patch_storage.rs`](src/instrument/patch_storage.rs) | Compact, versioned patch records for non-volatile storage |
| [`units.rs`](src/instrument/units.rs) | Prophet unit conversions (cutoff, envelope times) and SysEx packing |
| [`midi/`](src/instrument/midi) | CC and NRPN codec, program SysEx to and from `StoredProgram`, and what a Bank Select and Program Change load |
| [`sequencer/`](src/instrument/sequencer) | The two sequences of a Rev2 program, and their conversion to and from patterns |
| [`voice/`](src/instrument/voice) | Per-block signal chain: `VoiceDriver`, `VoiceBlock`, modulation, source engines, filter, amplifier, pan, envelopes, LFOs |
| [`layer.rs`](src/instrument/layer.rs) | `Layer`: a layer's patch, arpeggiator, patterns and effects around the shared `NotePlayer` |
| [`control.rs`](src/instrument/control.rs) | The Rev2's enums to and from the numbers of the shared `ControlMessage` |
| [`global_param.rs`](src/instrument/global_param.rs) | `GlobalParam`: layer mode, split point, volume, filter model and other parameters of the whole instrument, described by `GLOBAL_PARAMS` |
| [`engine.rs`](src/instrument/engine.rs) | `Synth`: top-level render loop and master volume |
| [`engine/layer_setup.rs`](src/instrument/engine/layer_setup.rs) | Normal, Stack, Split and Multi Mode as the layers' zones: keys, MIDI channels and voices |
| [`patterns.rs`](src/instrument/patterns.rs) | `ProgramPatterns`: the patterns of both layers, in memory of the host |
| [`layer/pattern.rs`](src/instrument/layer/pattern.rs) | The layer's patterns (`noctum_core::sequencer`): their notes, keys, edits and switches, and what their parameter rows move |
| [`layer/sequencers.rs`](src/instrument/layer/sequencers.rs) | The layer's pattern and arpeggiator one frame at a time: their events, planned without the voices, then applied to them (both renders) |
| [`engine/phases.rs`](src/instrument/engine/phases.rs), [`layer/phases.rs`](src/instrument/layer/phases.rs) | Rendering a period in phases (`render-phases`): period plan, segments, effects chains; the voice block chains are `noctum_core::voice::phases` |

The public entry point for hosts is
[`rev2::Synth`](src/instrument/engine.rs). Parameter and performance changes
arrive as `ControlMessage` values; patch layout and
defaults live in [`rev2::patch`](src/instrument/patch.rs).

## Quick start

```rust
use noctum_hesper::instrument::{FilterParam, ParamId, Synth};

let sample_rate = 44_100.0;
let mut engine = Synth::new(sample_rate);

engine.set_param(ParamId::Filter(FilterParam::Cutoff), 4_000.0); // Hz
engine.note_on(57, 0.9);

let mut interleaved = [0.0f32; 1024];
engine.process_interleaved(&mut interleaved, 2);
```

## Cargo features

Most features only forward to the `noctum-core` feature of the same name, so a
host chooses its build shape here: `wide-1` to `wide-4`, `wide-8`,
`voice-block-1` to `voice-block-4`, `voice-packs-*`, `filter-*`, `reverb-*`, `fast-math`, `downsampling` and
`oscillator-polyblep`. `noctum-core` needs exactly one `wide-*`.

| Feature | Effect |
| --- | --- |
| `engine-analog` (default) | Compiles the analog oscillator as a source engine of the Hesper voice |
| `engine-all` | Every engine |
| `reverb-all` (default) | Every reverb the Reverb effect can run (`GlobalParam::ReverbAlgorithm`); without a `reverb-*` feature only the Schroeder is built |
| `serde` (default) | Serialisation of patches and parameters (also turns on `noctum-core/serde`) |
| `profiling` | Render-stage profiling hooks (`noctum-core/profiling`); gates `process_interleaved_profiled` |
| `render-phases` (default) | Renders a period in phases that an executor can run on several threads, bit-identical to the per-sample render ([Engine Architecture](../docs/dev/src/instruments/hesper/engine-architecture.md#rendering-a-period)); without it the engine renders one sample at a time, as the Daisy builds do |
| `large-patterns` (default) | Up to 16 sequencer patterns per layer of 32 rows of 128 steps, 41 KB each and on the heap; without it, as in the Daisy builds, 2 per layer of 8 rows of 64 steps in 5 KB |
| `official-sysex-fixtures` | Opt-in factory-bank regression tests |

At least one engine is required. The engines do not select an instrument: `rev2`
and `prophet_08` are always compiled. The default features are `wide-4`,
`filter-all`, `reverb-all`, `serde`, `engine-analog`, `render-phases` and
`large-patterns`.

## Tests and benchmarks

Some integration tests construct a large `Synth` on the stack. Raise the
Rust thread stack with `RUST_MIN_STACK` (at least 16 MiB) or they abort with a
stack overflow:

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-hesper
make -C noctum-hesper test-matrix
cargo run --release -p noctum-tools --bin voice_block_perf
```

The Makefile sets `RUST_MIN_STACK` and runs thirteen feature configurations
(widths × math backends, Daisy-like smoke configs, polyBLEP, `engine-all`, the
Mini's shape and a Daisy shape rendered in phases). The host shapes render in
phases and the Daisy shapes one sample at a time, as their builds do.

`param_positions` pins what a stored program means: the parameters in the
order of `PARAM_POSITIONS` with their ranges, defaults and choices, and the
modulation sources and destinations, against
[`tests/golden/params-v1.txt`](tests/golden/params-v1.txt). A new parameter,
choice, source or destination goes at the end of its list, in the code and in
that file.

`render_golden` checks the engine's output bit for bit: the worst-case patch
(`rev2::stress`) in every layer mode at each filter oversampling value, and the
sequencers, against checksums in
[`tests/fixtures/render_golden/`](tests/fixtures/render_golden), one file per
build shape. They hold on every host, because the engine takes its maths from
`noctum_core::math` and not from the operating system; on x86, build with
`RUSTFLAGS="-C target-feature=+fma"` to round like 64-bit ARM. A change to how
the engine renders must keep them; a change to what it sounds like re-blesses
them, from an engine known to be right:

```bash
NOCTUM_BLESS_RENDER_GOLDEN=1 RUST_MIN_STACK=16777216 cargo test -p noctum-hesper --test render_golden
```

With `render-phases`, the `parallel_*` tests render the same cases with the
`noctum-parallel` worker pool on 1 to 4 threads, with slice caps of 16, 32,
128 and 512 frames, against the same checksums (a blessing run skips them).
That is sixteen renders of every case, so a build with debug assertions (the test
matrix) runs two of the combinations; `--release` or
`NOCTUM_PARALLEL_GATE=full` runs all of them.

Official Sequential factory-bank regressions are opt-in. They need the
gitignored factory `.syx` archives on disk:

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-hesper --features official-sysex-fixtures --test official_sysex_fixtures
```

They include the render checksums of every factory program at oversampling Off
and x4 (`render_golden`).

## Documentation

```bash
cargo doc --no-deps --open -p noctum-hesper
```
