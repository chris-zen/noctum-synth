# Noctum

A platform of synthesisers, written in Rust: instruments that play on your
computer and on hardware of their own.

**[Website](https://chris-zen.github.io/noctum-synth/)** ·
**[User guide](https://chris-zen.github.io/noctum-synth/guide/)** ·
**[Developer guide](https://chris-zen.github.io/noctum-synth/developers/)**

| Instrument | |
| --- | --- |
| [Hesper](docs/user/src/instruments/hesper/overview.md) | A virtual analog polysynth with two layers. Its architecture is based on that of the Sequential Prophet Rev2, and it speaks the Rev2 MIDI protocol |
| [Selkie](docs/user/src/instruments/selkie/overview.md) | A synth of exciters and resonators |
| [Talos](docs/user/src/instruments/talos/overview.md) | A drum synth of eight voices and thirteen drum models, on the desktop |

| Runs on | Status |
| --- | --- |
| [Desktop](docs/user/src/apps/desktop.md) (macOS, Linux) | Ready |
| [Micro](docs/user/src/hardware/micro.md) (Daisy Seed) | Hesper ready, Selkie experimental |
| [Mini](docs/user/src/hardware/mini.md) (Orange Pi Zero 2W) | In development |

The DSP algorithms draw on *Designing Software Synthesizer Plugins in C++* by
Will C. Pirkle, rewritten in Rust with SIMD so multiple voices are rendered in
parallel. Noctum is not affiliated with or endorsed by any synthesiser maker;
Prophet and Rev2 are trademarks of their owners.

## How it fits together

**Sound parts** (`noctum-core`: oscillators, filters, effects, arpeggiator),
**instruments** built from them (`noctum-hesper`, `noctum-selkie`, `noctum-talos`), and
**platforms** that run an instrument (the desktop app, Daisy Seed, Orange Pi).

| Path | Role |
| --- | --- |
| `noctum-core` | Sound parts, `#![no_std]`; names no instrument |
| `noctum-hesper` | The Hesper instrument, `#![no_std]`, built on `noctum-core` |
| `noctum-panel` | A hardware front panel's UI for any instrument (navigation, patch browser, pages, drawing, encoder decoding), `#![no_std]`; names no instrument |
| `noctum-hesper-panel` | Hesper hardware front panel's UI, `#![no_std]`, built on `noctum-panel` |
| `noctum-selkie-panel` | Selkie's hardware front panel UI, `#![no_std]`, built on `noctum-panel` |
| `noctum-selkie` | The Selkie instrument, `#![no_std]`, built on `noctum-core` |
| `noctum-desktop-core` | What every instrument in the desktop app shares |
| `noctum-desktop-hesper` | Hesper in the desktop app: panels, MIDI, patches, a library |
| `noctum-talos` | The Talos drum synth, `#![no_std]`, built on `noctum-core` |
| `noctum-desktop-selkie` | Selkie in the desktop app: panel, MIDI, patches, a library |
| `noctum-desktop-talos` | Talos in the desktop app: panel with pads, MIDI, programs, a library |
| `noctum-desktop` | Noctum, the desktop app around the instruments |
| `noctum-tools`, `noctum-capture`, `noctum-research` | Host-only measurement, capture and oscillator research |
| `hardware/` | Daisy Seed firmware and BSP, Raspberry Pi and Orange Pi images and firmware |

The [workspace map](docs/dev/src/sdk/workspace.md) has the dependency diagram and
says which crate to change for what.

## Running the desktop app

```bash
cargo build --release
cargo run --release -p noctum-desktop
```

Settings, the autosaved patch and saved patches live in the platform config
folder (layout: [Desktop Application](docs/user/src/apps/desktop.md#where-files-are-kept)). To run several copies side by side (for example one per git worktree)
without them sharing state, give each its own folder:

```bash
cargo run --release -p noctum-desktop -- --config /tmp/noctum-feature-a
```

`--config` can be combined with the optional MIDI port, audio output and audio
input arguments: `noctum-desktop [--config <dir>] [midi-port] [audio-output] [audio-input]`.

To design sounds with an AI client, enable **Settings → MCP server** and
connect, for example, Claude Code:

```bash
claude mcp add --transport http noctum http://127.0.0.1:7411/mcp
```

See [AI Sound Design (MCP)](docs/user/src/apps/mcp.md) for the tools and options.

## Documentation

The documentation is published at
<https://chris-zen.github.io/noctum-synth/>. It is built with
[mdBook](https://rust-lang.github.io/mdBook/) from [`docs`](docs), and rebuilt on every
push to `main`. To read it locally:

```bash
cargo install mdbook mdbook-mermaid
docs/build.sh   # then open docs/site/index.html
```

The build draws the guide's panel pictures from the panel tests, so it needs
cargo too. `docs/make-audio.sh` renders the sounds of the landing page.

## Requirements

- [Rust](https://rustup.rs/) 1.93 or newer
- An audio output device
- Optional: a MIDI keyboard or controller

## Development

```bash
RUST_MIN_STACK=16777216 cargo test --workspace
cargo doc --no-deps --open -p noctum-core -p noctum-hesper
cargo run --release -p noctum-tools --bin voice_block_perf
cargo run --release -p noctum-tools --bin filter_perf
make test-selkie-matrix
make test-talos-matrix
cargo deny check advisories bans licenses sources
```

External synth reference capture (`noctum-capture`) docs and CLI:
[`noctum-capture/README.md`](noctum-capture/README.md).
End-to-end oscillator characterisation (capture → extract):
[`noctum-capture/docs/characterise-a-synth.md`](noctum-capture/docs/characterise-a-synth.md).

Some `noctum-hesper` integration tests build large `Synth` values on the
stack. Set `RUST_MIN_STACK` to at least **16 MiB** (`16777216`):

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-hesper --tests
```

## License

MIT — see the [LICENSE](LICENSE) field in each crate's `Cargo.toml`.
