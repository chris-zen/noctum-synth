# AGENTS.md

Noctum — a platform of synthesisers in Rust: the instruments Hesper (based on the Prophet Rev2's architecture) and Selkie, on the desktop, Micro and Mini, and the drum synth Talos, on the desktop only.

| Path | Role |
| --- | --- |
| [`noctum-core/`](noctum-core) | `#![no_std]` DSP library: generic parts only; names no instrument |
| [`noctum-placement/`](noctum-placement) | `#[audio_rate]` / `#[control_rate]`: which code goes in fast memory |
| [`noctum-hesper/`](noctum-hesper) | `#![no_std]` Hesper on `noctum-core`: [`instrument`](noctum-hesper/src/instrument), [`prophet_08`](noctum-hesper/src/prophet_08), [`program`](noctum-hesper/src/program.rs) |
| [`noctum-selkie/`](noctum-selkie) | `#![no_std]` Selkie instrument on `noctum-core`: an exciter drives a swappable resonator |
| [`noctum-talos/`](noctum-talos) | `#![no_std]` Talos drum synth on `noctum-core`: eight voices, each with any of 13 drum models |
| [`noctum-protocol/`](noctum-protocol) | `#![no_std]` preset format: records of Protocol Buffers messages; names no instrument's parameters |
| [`noctum-parallel/`](noctum-parallel) | Host-only (`std`) worker pool that runs an engine's render jobs on several threads, with core pinning and `SCHED_FIFO`; names no instrument |
| [`noctum-panel/`](noctum-panel) | `#![no_std]` front panel UI on `noctum-core` for any instrument: navigation, patch browser, parameter and settings pages, drawing, status bar, EC11 decoding from pin levels; no hardware, names no instrument |
| [`noctum-hesper-panel/`](noctum-hesper-panel) | `#![no_std]` Hesper front panel UI on `noctum-panel`: its pages, special knobs and own views; no hardware |
| [`noctum-selkie-panel/`](noctum-selkie-panel) | `#![no_std]` Selkie front panel UI on `noctum-panel`: its pages, model drawings and mod matrix; no hardware |
| [`noctum-analysis/`](noctum-analysis) | Host-only audio analysis: loading, spectra, pitch, separation |
| [`noctum-desktop-core/`](noctum-desktop-core) | What every instrument in the desktop app shares; names no instrument |
| [`noctum-desktop-hesper/`](noctum-desktop-hesper) | Hesper in the desktop app, a library: panels, MIDI, answers to the MCP tools |
| [`noctum-desktop-selkie/`](noctum-desktop-selkie) | Selkie in the desktop app, a library: its panels, MIDI, answers to the MCP tools |
| [`noctum-desktop-talos/`](noctum-desktop-talos) | Talos in the desktop app, a library: its panel with pads, MIDI, answers to the MCP tools |
| [`noctum-desktop/`](noctum-desktop) | Noctum, the desktop app: the window and audio session around the instruments |
| [`noctum-tools/`](noctum-tools) | Host-only binaries |
| [`noctum-capture/`](noctum-capture) | Host MIDI/audio capture + extraction |
| [`noctum-research/`](noctum-research) | Oscillator experiments and reference models |
| [`hardware/daisy/firmware/`](hardware/daisy/firmware) | Micro firmware, including the front panel's hardware ([`src/ui`](hardware/daisy/firmware/src/ui)) |
| [`hardware/daisy/embassy-daisy/`](hardware/daisy/embassy-daisy) | Daisy BSP |
| [`hardware/rpi/`](hardware/rpi) | Pi Buildroot images + `noctum` firmware |
| [`hardware/orange-pi/`](hardware/orange-pi) | Orange Pi Buildroot images (shares `hardware/rpi/` tooling) |

Authoritative Cursor rules: [`.cursor/rules/`](.cursor/rules) (do not restate here).

Dependency direction and "which crate do I change": [`docs/dev/src/sdk/workspace.md`](docs/dev/src/sdk/workspace.md).

`noctum-core` and `noctum-hesper` stay `no_std`. Host tooling → `noctum-tools` only, except helpers that need the Daisy firmware workspace → [`hardware/daisy/firmware/tools-host`](hardware/daisy/firmware/tools-host).

`noctum-core` never names an instrument: Cargo enforces it, since instruments are crates that depend on it. An instrument is a crate named after it (`noctum-hesper`). See [`noctum-core/README.md`](noctum-core/README.md#overview) and [`docs/dev/src/sdk/adding-an-instrument.md`](docs/dev/src/sdk/adding-an-instrument.md).

## Plans

- Plans and their results live in `plans/` of the main checkout (the first entry of `git worktree list`), not in a worktree. Open ones sit in `plans/`; loose ends and ideas go in `plans/BACKLOG.md`.
- `plans/archive/` is history. Don't read or search it unless asked, never implement from it, and never treat it as describing the current code: check `main`.
- Before a worktree is closed or removed, archive its finished, superseded or dropped plans, including any in the worktree's own `plans/`: move each topic's plans and results together into `plans/archive/YYYY-MM-DD-<topic>/` (date the work was planned), put the "ARCHIVED" banner the other files have at the top of each Markdown file, and add a row to `plans/archive/README.md`. Unfinished ones stay in `plans/`. Never delete or overwrite a plan.

## Commands & docs

- Before measuring or comparing DSP performance, read [the performance measurement guide](hardware/daisy/firmware/PERFORMANCE.md): timing scopes, feature flags, counter ownership, and production versus profiling builds.
- Harness, workspace tests (`RUST_MIN_STACK`), tooling entrypoints: [`README.md` § Development](README.md#development), [`README.md` § Running](README.md#running-the-development-harness)
- Oscillator characterisation (capture → extract): [`noctum-capture/docs/characterise-a-synth.md`](noctum-capture/docs/characterise-a-synth.md)
- Core tests / `test-matrix`: [`noctum-core/README.md` § Tests](noctum-core/README.md#tests-and-benchmarks); instrument tests (`RUST_MIN_STACK`) and matrix: [`noctum-hesper/README.md` § Tests](noctum-hesper/README.md#tests-and-benchmarks); Selkie tests and matrix (`make test-selkie-matrix`): [`noctum-selkie/README.md` § Tests](noctum-selkie/README.md#tests); Talos (`make test-talos-matrix`): [`noctum-talos/README.md` § Tests](noctum-talos/README.md#tests)
- Front panel tests, and the golden screens that pin the Hesper panel: [`noctum-panel/README.md` § Tests](noctum-panel/README.md#tests)
- Tool catalog & per-bin CLI: [`noctum-tools/README.md`](noctum-tools/README.md)
- Analog-osc research Python: [`plans/analog-osc/research/scripts/`](plans/analog-osc/research/scripts)
- Docs site: [`README.md` § Documentation](README.md#documentation) → [`docs/`](docs). After changing Markdown, run `docs/build.sh` and `python3 -I docs/check-links.py`. User guide: instrument pages say what, panel and desktop pages say how.
