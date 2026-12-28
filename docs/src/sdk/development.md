# Development Workflow

How the crates fit together is in the [Workspace Map](workspace.md). Rust API
reference material is generated separately from this narrative book.

## Requirements

- Rust 1.93 or newer.
- An audio output device to run the desktop app.
- Optional MIDI keyboard or controller.
- `mdbook` and `mdbook-mermaid` to author this book.

Install the documentation tools:

```bash
cargo install mdbook mdbook-mermaid
```

## Common commands

Run all workspace tests (raise the thread stack for large `SynthEngine`
integration tests — see the root README):

```bash
RUST_MIN_STACK=16777216 cargo test --workspace
```

Run the build shapes of the sound parts and of each instrument, as CI does:

```bash
make test-core-matrix
make test-hesper-matrix
make test-selkie-matrix
```

Generate Rust API documentation:

```bash
cargo doc --no-deps -p noctum-core -p noctum-hesper
```

Run the desktop app:

```bash
cargo run --release -p noctum-desktop
```

Run performance tools:

```bash
cargo run --release -p noctum-tools --bin voice_block_perf
cargo run --release -p noctum-tools --bin filter_perf
```

Serve or build the documentation site:

```bash
mdbook serve docs
mdbook build docs
```

## Writing this book

Source files live under `docs/src`; `docs/src/SUMMARY.md` controls navigation.
Keep Synthesizer pages in player and sound-designer language. Keep Rust types,
threading, data layout, and host code in SDK pages. Mermaid figures stay in
Markdown fenced blocks and are transformed by `mdbook-mermaid`.
