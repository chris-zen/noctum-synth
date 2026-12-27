# Workspace Map

The Rust workspace has six layers, and two libraries beside them. Each layer
depends only on the ones above it in this list, and Cargo enforces that: a crate
cannot name what it cannot depend on.

| Layer | Crates | Runs on |
| --- | --- | --- |
| Sound parts | [`synth-core`](../../../synth-core) | everywhere (`#![no_std]`) |
| Instruments | [`synth-prophet`](../../../synth-prophet) (modules `rev2`, `prophet_08`, `program`), [`synth-chimera`](../../../synth-chimera) | everywhere (`#![no_std]`) |
| Front panel | [`synth-panel`](../../../synth-panel) (for any instrument; names none), [`synth-prophet-rev2-panel`](../../../synth-prophet-rev2-panel), [`synth-chimera-panel`](../../../synth-chimera-panel) | hardware instruments (`#![no_std]`) |
| Desktop host | [`synth-desktop-core`](../../../synth-desktop-core) | desktop only |
| Desktop instruments | [`synth-desktop-prophet-rev2`](../../../synth-desktop-prophet-rev2), [`synth-desktop-chimera`](../../../synth-desktop-chimera) | desktop only |
| Desktop app | [`synth-desktop`](../../../synth-desktop) | desktop only |

```mermaid
flowchart TD
    Core["synth-core<br/>sound parts"]
    Prophet["synth-prophet<br/>instruments"]
    Chimera["synth-chimera<br/>instrument"]
    DCore["synth-desktop-core<br/>desktop host"]
    DRev2["synth-desktop-prophet-rev2<br/>the Rev2 in the app"]
    DChimera["synth-desktop-chimera<br/>Chimera in the app"]
    App["synth-desktop<br/>desktop app"]
    FW["hardware firmware<br/>noctum-micro, noctum"]
    Panel["synth-prophet-rev2-panel<br/>Rev2 front panel UI"]
    ChimeraPanel["synth-chimera-panel<br/>Chimera front panel UI"]
    PanelParts["synth-panel<br/>front panel for any instrument"]
    Prophet --> Core
    Chimera --> Core
    PanelParts --> Core
    Panel --> PanelParts
    Panel --> Prophet
    ChimeraPanel --> PanelParts
    ChimeraPanel --> Chimera
    FW --> Panel
    App --> DRev2
    App --> DChimera
    App --> DCore
    DRev2 --> Prophet
    DRev2 --> DCore
    DChimera --> Chimera
    DChimera --> DCore
    FW --> ChimeraPanel
    FW --> Chimera
    FW --> Prophet
    Parallel["synth-parallel<br/>worker pool (host)"]
    Parallel --> Core
    FW -.-> Parallel
    DCore --> Parallel
    DRev2 --> Parallel
```

`synth-desktop-core` depends on no instrument; `synth-desktop-prophet-rev2` and
`synth-desktop-chimera` each join it to one. `synth-desktop` is the only crate
that knows every instrument of the desktop app. The instruments know neither it
nor each other.

[`synth-analysis`](../../../synth-analysis) is a host-only library beside the
layers: it depends on no other crate here, and the desktop host and the tools
use it to measure audio.

[`synth-parallel`](../../../synth-parallel) is a host-only (`std`) library
beside the layers too: a worker pool that runs the render chains of any engine
that implements `synth_core::jobs::PhasedEngine` on several threads, with core
pinning and `SCHED_FIFO` for the workers. It depends only on `synth-core` and
names no instrument; hosts (the Mini firmware and the desktop app) join it
to an instrument.

Beside these are the host-only tools. They depend on the sound parts and the
instruments, and nothing depends on them:

| Crate | Purpose |
| --- | --- |
| [`synth-tools`](../../../synth-tools) | Performance and measurement binaries |
| [`synth-capture`](../../../synth-capture) | Drives an external synth over MIDI, records it, and extracts oscillator cycles. See [`characterise-a-synth.md`](../../../synth-capture/docs/characterise-a-synth.md) |
| [`synth-research`](../../../synth-research) | Oscillator experiments and reference models |

Firmware for the hardware platforms is under
[`hardware/`](../../../hardware), outside the workspace. The Daisy one has its
own host helpers in
[`tools-host`](../../../hardware/daisy/firmware/tools-host).

## Which crate do I change?

| I want to change… | Crate |
| --- | --- |
| An oscillator, a filter, an effect's DSP block, the arpeggiator | `synth-core` |
| A Rev2 parameter, patch, MIDI mapping, sequencer, voice, or effect choice and knob mapping | `synth-prophet` |
| A Chimera parameter, patch, macro law or voice | `synth-chimera` |
| What is on the Rev2's pages, its special knobs, and its views of layers, mod matrix and sequencer | `synth-prophet-rev2-panel` |
| What is on Chimera's pages, its model drawings and its mod matrix view | `synth-chimera-panel` |
| How any front panel works, looks and reads: moving between views and pages, patch browser, canvas, widgets, status bar, what a detent is worth, units | `synth-panel` |
| A board's own settings pages (choices, text, buttons, a QR code) on that screen | the board's firmware describes them as data; `synth-panel` draws them with the `settings` feature |
| Quadrature, debouncing, acceleration, long press | `synth-panel` (`encoders`) |
| The Micro's screen bus, pins, and each instrument's screen task | [`hardware/daisy/firmware/src/ui`](../../../hardware/daisy/firmware/src/ui) |
| Audio devices, MIDI ports and their settings, patches and history, knobs and MIDI learn, the pattern editor and transport bar, the config folder, the MCP transport, what a tool can ask of an instrument (`McpOp`) | `synth-desktop-core` |
| A Rev2 panel, what the sequencer views ask of the Rev2, its own settings, or what an MCP tool does to it | `synth-desktop-prophet-rev2` |
| Chimera's panel, its controllers, or its patches in the app | `synth-desktop-chimera` |
| The window, its top bar and status bar, selecting an instrument, which one the MIDI inputs play, the order of a frame, an MCP tool with its arguments and description, the command line | `synth-desktop` |
| How audio is analysed (spectra, pitch, separation) | `synth-analysis` |
| How render jobs are spread over threads, pinned or prioritised | `synth-parallel` |
| Timing or measurement tools | `synth-tools` |
| Firmware for Daisy or Pi | `hardware/` |

`synth-core` and the instruments also use
[`synth-placement`](../../../synth-placement), two attributes that mark the code
with an audio deadline. Mark a new per-sample function with `#[audio_rate]`, and
a new control-rate one with `#[control_rate]`, so that firmware can put it in
fast memory.

An instrument keeps the audio thread's work in one engine. To use more than one
core, the Rev2 engine splits a period into phases (a sequencer plan, then voice
and effects chains per segment) and leaves the threads to a runner: the engine
crate stays `no_std`, and the runner that owns threads is a host crate
(`synth-parallel`). The API is in [Phased Rendering](phased-rendering.md), and
how the Rev2 cuts a period in
[Rendering a period](../instruments/prophet-rev2/engine-architecture.md#rendering-a-period).

## Where things go

- [Shared Parts](shared-parts.md) says what is shared and what is not shared
  yet. [Adding an Instrument](adding-an-instrument.md) says how to add an
  instrument, also to the desktop app.
- The config folder layout is described once, in the
  [desktop application](../apps/desktop.md#where-files-are-kept).
- Tests and the stack size they need are in
  [`synth-prophet`'s README](../../../synth-prophet/README.md#tests-and-benchmarks);
  commands are in [Development Workflow](development.md).
