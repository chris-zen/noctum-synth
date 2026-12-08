# AGENTS.md

Noctum Synth — Prophet Rev2–inspired VA synth (Rust + Daisy).

| Path | Role |
| --- | --- |
| [`synth-core/`](synth-core/) | `#![no_std]` DSP library: generic parts plus one module per instrument ([`prophet_rev2`](synth-core/src/prophet_rev2/)) |
| [`synth-app/`](synth-app/) | Desktop harness |
| [`synth-tools/`](synth-tools/) | Host-only binaries |
| [`synth-capture/`](synth-capture/) | Host MIDI/audio capture + extraction |
| [`hardware/daisy/firmware/`](hardware/daisy/firmware/) | Micro firmware |
| [`hardware/daisy/embassy-daisy/`](hardware/daisy/embassy-daisy/) | Daisy BSP |
| [`hardware/rpi/`](hardware/rpi/) | Pi Buildroot images + `synth-rpi` firmware |

Authoritative Cursor rules: [`.cursor/rules/`](.cursor/rules/) (do not restate here).

`synth-core` stays `no_std`. Host tooling → `synth-tools` only.

In `synth-core`, generic code never names an instrument module; instrument code goes under the module named after its front panel. See [`synth-core/README.md`](synth-core/README.md#overview).

## Commands & docs

- Before measuring or comparing DSP performance, read [the performance measurement guide](hardware/daisy/firmware/PERFORMANCE.md): timing scopes, feature flags, counter ownership, and production versus profiling builds.
- Harness, workspace tests (`RUST_MIN_STACK`), tooling entrypoints: [`README.md` § Development](README.md#development), [`README.md` § Running](README.md#running-the-development-harness)
- Oscillator characterisation (capture → extract → measured bank): [`synth-capture/docs/characterise-a-synth.md`](synth-capture/docs/characterise-a-synth.md)
- Core tests / `test-matrix`: [`synth-core/README.md` § Tests](synth-core/README.md#tests-and-benchmarks)
- Tool catalog & per-bin CLI: [`synth-tools/README.md`](synth-tools/README.md)
- Analog-osc research Python: [`plans/analog-osc/research/scripts/`](plans/analog-osc/research/scripts/)
- mdBook: [`README.md` § Documentation](README.md#documentation) → [`docs/`](docs/)
