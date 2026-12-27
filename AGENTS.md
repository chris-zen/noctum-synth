# AGENTS.md

Noctum Synth — Prophet Rev2–inspired VA synth (Rust + Daisy).

| Path | Role |
| --- | --- |
| [`synth-core/`](synth-core) | `#![no_std]` DSP library: generic parts only; names no instrument |
| [`synth-placement/`](synth-placement) | `#[audio_rate]` / `#[control_rate]`: which code goes in fast memory |
| [`synth-prophet/`](synth-prophet) | `#![no_std]` Prophet instruments on `synth-core`: [`rev2`](synth-prophet/src/rev2), [`prophet_08`](synth-prophet/src/prophet_08), [`program`](synth-prophet/src/program.rs) |
| [`synth-chimera/`](synth-chimera) | `#![no_std]` Chimera instrument on `synth-core`: an exciter drives a swappable resonator |
| [`synth-parallel/`](synth-parallel) | Host-only (`std`) worker pool that runs an engine's render jobs on several threads, with core pinning and `SCHED_FIFO`; names no instrument |
| [`synth-panel/`](synth-panel) | `#![no_std]` front panel UI on `synth-core` for any instrument: navigation, patch browser, parameter and settings pages, drawing, status bar, EC11 decoding from pin levels; no hardware, names no instrument |
| [`synth-prophet-rev2-panel/`](synth-prophet-rev2-panel) | `#![no_std]` Rev2 front panel UI on `synth-panel`: its pages, special knobs and own views; no hardware |
| [`synth-chimera-panel/`](synth-chimera-panel) | `#![no_std]` Chimera front panel UI on `synth-panel`: its pages, model drawings and mod matrix; no hardware |
| [`synth-analysis/`](synth-analysis) | Host-only audio analysis: loading, spectra, pitch, separation |
| [`synth-desktop-core/`](synth-desktop-core) | What every instrument in the desktop app shares; names no instrument |
| [`synth-desktop-prophet-rev2/`](synth-desktop-prophet-rev2) | The Prophet Rev2 in the desktop app, a library: panels, MIDI, answers to the MCP tools |
| [`synth-desktop-chimera/`](synth-desktop-chimera) | Chimera in the desktop app, a library: its panels, MIDI, answers to the MCP tools |
| [`synth-desktop/`](synth-desktop) | Noctum, the desktop app: the window and audio session around the instruments |
| [`synth-tools/`](synth-tools) | Host-only binaries |
| [`synth-capture/`](synth-capture) | Host MIDI/audio capture + extraction |
| [`synth-research/`](synth-research) | Oscillator experiments and reference models |
| [`hardware/daisy/firmware/`](hardware/daisy/firmware) | Micro firmware, including the front panel's hardware ([`src/ui`](hardware/daisy/firmware/src/ui)) |
| [`hardware/daisy/embassy-daisy/`](hardware/daisy/embassy-daisy) | Daisy BSP |
| [`hardware/rpi/`](hardware/rpi) | Pi Buildroot images + `noctum` firmware |
| [`hardware/orange-pi/`](hardware/orange-pi) | Orange Pi Buildroot images (shares `hardware/rpi/` tooling) |

Authoritative Cursor rules: [`.cursor/rules/`](.cursor/rules) (do not restate here).

Dependency direction and "which crate do I change": [`docs/src/sdk/workspace.md`](docs/src/sdk/workspace.md).

`synth-core` and `synth-prophet` stay `no_std`. Host tooling → `synth-tools` only, except helpers that need the Daisy firmware workspace → [`hardware/daisy/firmware/tools-host`](hardware/daisy/firmware/tools-host).

`synth-core` never names an instrument: Cargo enforces it, since instruments are crates that depend on it. An instrument is a crate named after the front panel (`synth-prophet`). See [`synth-core/README.md`](synth-core/README.md#overview) and [`docs/src/sdk/adding-an-instrument.md`](docs/src/sdk/adding-an-instrument.md).

## Plans

- Plans and their results live in `plans/` of the main checkout (the first entry of `git worktree list`), not in a worktree. Open ones sit in `plans/`; loose ends and ideas go in `plans/BACKLOG.md`.
- `plans/archive/` is history. Don't read or search it unless asked, never implement from it, and never treat it as describing the current code: check `main`.
- Before a worktree is closed or removed, archive its finished, superseded or dropped plans, including any in the worktree's own `plans/`: move each topic's plans and results together into `plans/archive/YYYY-MM-DD-<topic>/` (date the work was planned), put the "ARCHIVED" banner the other files have at the top of each Markdown file, and add a row to `plans/archive/README.md`. Unfinished ones stay in `plans/`. Never delete or overwrite a plan.

## Commands & docs

- Before measuring or comparing DSP performance, read [the performance measurement guide](hardware/daisy/firmware/PERFORMANCE.md): timing scopes, feature flags, counter ownership, and production versus profiling builds.
- Harness, workspace tests (`RUST_MIN_STACK`), tooling entrypoints: [`README.md` § Development](README.md#development), [`README.md` § Running](README.md#running-the-development-harness)
- Oscillator characterisation (capture → extract → measured bank): [`synth-capture/docs/characterise-a-synth.md`](synth-capture/docs/characterise-a-synth.md)
- Core tests / `test-matrix`: [`synth-core/README.md` § Tests](synth-core/README.md#tests-and-benchmarks); instrument tests (`RUST_MIN_STACK`) and matrix: [`synth-prophet/README.md` § Tests](synth-prophet/README.md#tests-and-benchmarks); Chimera tests and matrix (`make test-chimera-matrix`, release mode): [`synth-chimera/README.md` § Tests](synth-chimera/README.md#tests)
- Front panel tests, and the golden screens that pin the Rev2 panel: [`synth-panel/README.md` § Tests](synth-panel/README.md#tests)
- Tool catalog & per-bin CLI: [`synth-tools/README.md`](synth-tools/README.md)
- Analog-osc research Python: [`plans/analog-osc/research/scripts/`](plans/analog-osc/research/scripts)
- mdBook: [`README.md` § Documentation](README.md#documentation) → [`docs/`](docs)
