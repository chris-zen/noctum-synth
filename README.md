# Noctum Synth

A hobby project to build a virtual-analog synthesizer inspired by the
**Sequential Prophet Rev2** — the 8/16-voice, modulation-rich polysynth that
defined a generation of pad, lead, and bass sounds. It is not a clone, but the
voice architecture and modulation philosophy follow the Rev2 closely enough that
familiar patches should translate in spirit.

The DSP algorithms draw on *Designing Software Synthesizer Plugins in C++* by
Will C. Pirkle, rewritten in Rust with SIMD so multiple voices are rendered in
parallel.

## Models

The same DSP internals will ship across multiple hardware models — different
voice counts and form factors, one shared engine.

| Model | Platform | Voices | Status |
| --- | --- | --- | --- |
| [Micro 4](docs/src/products/micro-4.md) | Daisy Seed 1.1 | 4 | Supported |
| [Micro 1](docs/src/products/micro-1.md) | Daisy Seed 1.1 | 1 | Supported |
| [Mini](docs/src/products/mini.md) | Raspberry Pi Zero 2 | TBD | In development |
| [Pro Digital](docs/src/products/roadmap.md#pro-digital) | Raspberry Pi 4 | TBD | In development |
| [Pro Analog](docs/src/products/roadmap.md#pro-analog) | TBD | TBD | Far roadmap |

## Project structure

- `synth-research` — oscillator experiments, ideal reference, and comparison metrics; depends on core
- `synth-core` — portable `#![no_std]` library of generic parts (DSP, effects, arpeggiator, voice layout); names no instrument
- `synth-prophet` — the Prophet instruments on top of `synth-core`: the Rev2 (`rev2`: voice engine, patch, MIDI codec, sequencers) and the Prophet '08 program importer
- `synth-desktop-prophet-rev2` — desktop development harness
- `synth-tools` — host-side perf, measurement, and measured-bank tooling
- `synth-capture` — host-only MIDI/audio capture and cycle extraction for external synth references
- `hardware/daisy/firmware` — Micro firmware (`noctum-micro`) for Daisy Seed 1.1
- `hardware/daisy/embassy-daisy` — Embassy-based Board Support Package (BSP) for Daisy Seed
- `hardware/rpi` — Mini / Pro Digital Buildroot images and `synth-rpi` userspace firmware

## Running the development harness

```bash
cargo build --release
cargo run --release -p synth-desktop-prophet-rev2
```

Settings, the autosaved patch and saved patches live in the platform config
folder. To run several copies side by side (for example one per git worktree)
without them sharing state, give each its own folder:

```bash
cargo run --release -p synth-desktop-prophet-rev2 -- --config /tmp/noctum-feature-a
```

`--config` can be combined with the optional MIDI port, audio output and audio
input arguments: `synth-desktop-prophet-rev2 [--config <dir>] [midi-port] [audio-output] [audio-input]`.

To design sounds with an AI client, enable **Settings → MCP server** and
connect, for example, Claude Code:

```bash
claude mcp add --transport http noctum http://127.0.0.1:7411/mcp
```

See [AI Sound Design (MCP)](docs/src/apps/mcp.md) for the tools and options.

## Documentation

Project documentation is built with [mdBook](https://rust-lang.github.io/mdBook/)
and served at [`docs`](docs):

```bash
cargo install mdbook mdbook-mermaid
mdbook serve docs
```

## Requirements

- [Rust](https://rustup.rs/) 1.93 or newer
- An audio output device
- Optional: a MIDI keyboard or controller

## Development

```bash
RUST_MIN_STACK=16777216 cargo test --workspace
cargo doc --no-deps --open -p synth-core -p synth-prophet
cargo run --release -p synth-tools --bin voice_block_perf
cargo run --release -p synth-tools --bin filter_perf
cargo deny check advisories bans licenses sources
```

External synth reference capture (`synth-capture`) docs and CLI:
[`synth-capture/README.md`](synth-capture/README.md).
End-to-end oscillator characterisation (capture → extract → measured bank):
[`synth-capture/docs/characterise-a-synth.md`](synth-capture/docs/characterise-a-synth.md).

Some `synth-prophet` integration tests build large `SynthEngine` values on the
stack. Set `RUST_MIN_STACK` to at least **16 MiB** (`16777216`):

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-prophet --tests
```

## License

MIT — see the [LICENSE](LICENSE) field in each crate's `Cargo.toml`.
