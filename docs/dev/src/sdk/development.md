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

Run all workspace tests (raise the thread stack for large `Synth`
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
docs/build.sh          # the whole site, in docs/site
mdbook serve docs/user # or docs/dev, while writing
```

## Writing this book

There are two books, [`docs/user`](https://github.com/chris-zen/noctum-synth/tree/main/docs/user) and [`docs/dev`](https://github.com/chris-zen/noctum-synth/tree/main/docs/dev), each with
its own `src/SUMMARY.md` for navigation. The landing page is in `docs/landing`,
and what the books share in `docs/theme`.
Keep user guide pages in player and sound-designer language. Keep Rust types,
threading, data layout, and host code in the developer guide. Mermaid figures stay in
Markdown fenced blocks and are transformed by `mdbook-mermaid`.
