# Start Here

This guide is for those who work on Noctum itself. To play its instruments, read
the [user guide](../guide/overview.html).

Noctum is written in Rust. The sound, the instruments and the front panel are
`#![no_std]` libraries, so the same code runs on a computer and on a board.

## The repository

| Folder | Holds |
| --- | --- |
| `noctum-core`, `noctum-placement` | Sound parts shared by every instrument |
| `noctum-hesper`, `noctum-selkie` | The instruments |
| `noctum-*panel` | The front panel of the hardware |
| `noctum-desktop*` | The desktop app |
| `noctum-tools`, `noctum-analysis`, `noctum-capture`, `noctum-research` | Host-only tools |
| `hardware/` | Firmware and images for the boards, outside the Cargo workspace |
| `docs/` | This site |

The [Workspace Map](sdk/workspace.md) says how the crates depend on each other and
which one to change.

## First run

```bash
cargo run --release -p noctum-desktop
RUST_MIN_STACK=16777216 cargo test --workspace
```

More in [Development Workflow](sdk/development.md). For a board, start at
[Platform Overview](platforms/overview.md).
