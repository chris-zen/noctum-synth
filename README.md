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

The same instrument ships across multiple hardware models — different voice
counts and form factors, one shared engine.

| Model | Platform | Voices | Status |
| --- | --- | --- | --- |
| [Micro 6](docs/src/products/micro-6.md) (default) | Daisy Seed 1.1 | 6 | Supported |
| [Micro 4](docs/src/products/micro-4.md) | Daisy Seed 1.1 | 4 | Supported |
| [Micro 1](docs/src/products/micro-1.md) | Daisy Seed 1.1 | 1 | Supported |
| [Mini](docs/src/products/mini.md) | Orange Pi Zero 2W | 16 | In development |
| [Pro Digital](docs/src/products/roadmap.md#pro-digital) | Raspberry Pi 4 | TBD | In development |
| [Pro Analog](docs/src/products/roadmap.md#pro-analog) | TBD | TBD | Far roadmap |

## How it fits together

Noctum is a platform with three independent parts: **sound parts** (`synth-core`:
oscillators, filters, effects, arpeggiator), **instruments** built from them
(`synth-prophet`: the Prophet Rev2 is the first), and **platforms** that run an
instrument (the desktop app, Daisy Seed, Raspberry Pi). A model is one
instrument on one platform with a voice count.

| Path | Role |
| --- | --- |
| `synth-core` | Sound parts, `#![no_std]`; names no instrument |
| `synth-prophet` | The Prophet instruments, `#![no_std]`, built on `synth-core` |
| `synth-panel` | A hardware front panel's UI for any instrument (navigation, patch browser, pages, drawing, encoder decoding), `#![no_std]`; names no instrument |
| `synth-prophet-rev2-panel` | The Prophet Rev2 hardware front panel's UI, `#![no_std]`, built on `synth-panel` |
| `synth-chimera-panel` | Chimera's hardware front panel UI, `#![no_std]`, built on `synth-panel` |
| `synth-desktop-core` | What every instrument in the desktop app shares |
| `synth-desktop-prophet-rev2` | The Rev2 in the desktop app: panels, MIDI, MCP tools, a library |
| `synth-desktop` | Noctum, the desktop app around the instruments |
| `synth-chimera`, `synth-desktop-chimera` | Chimera, a mono exciter and resonator synth (working name), and its desktop app |
| `synth-tools`, `synth-capture`, `synth-research` | Host-only measurement, capture and oscillator research |
| `hardware/` | Daisy Seed firmware and BSP, Raspberry Pi and Orange Pi images and firmware |

The [workspace map](docs/src/sdk/workspace.md) has the dependency diagram and
says which crate to change for what.

## Running the development harness

```bash
cargo build --release
cargo run --release -p synth-desktop
```

Settings, the autosaved patch and saved patches live in the platform config
folder (layout: [Desktop Application](docs/src/apps/desktop.md#where-files-are-kept)). To run several copies side by side (for example one per git worktree)
without them sharing state, give each its own folder:

```bash
cargo run --release -p synth-desktop -- --config /tmp/noctum-feature-a
```

`--config` can be combined with the optional MIDI port, audio output and audio
input arguments: `synth-desktop [--config <dir>] [midi-port] [audio-output] [audio-input]`.

To design sounds with an AI client, enable **Settings → MCP server** and
connect, for example, Claude Code:

```bash
claude mcp add --transport http noctum http://127.0.0.1:7411/mcp
```

See [AI Sound Design (MCP)](docs/src/apps/mcp.md) for the tools and options.
Chimera has a smaller server of its own, on another port: see
[`synth-desktop-chimera`](synth-desktop-chimera/README.md#mcp-server).

Chimera's app runs with `cargo run --release -p synth-desktop-chimera`.

## Documentation

The documentation is published at
<https://chris-zen.github.io/noctum-synth/>. It is built with
[mdBook](https://rust-lang.github.io/mdBook/) from [`docs`](docs), and rebuilt on every
push to `main`. To read it locally:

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
make test-chimera-matrix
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
