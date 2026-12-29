# Workspace Map

The Rust workspace has six layers, and two libraries beside them. Each layer
depends only on the ones above it in this list, and Cargo enforces that: a crate
cannot name what it cannot depend on.

| Layer | Crates | Runs on |
| --- | --- | --- |
| Sound parts | [`noctum-core`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-core) | everywhere (`#![no_std]`) |
| Instruments | [`noctum-hesper`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-hesper) (modules `instrument`, `prophet_08`, `program`), [`noctum-selkie`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-selkie), [`noctum-talos`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-talos) (drums) | everywhere (`#![no_std]`) |
| Front panel | [`noctum-panel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-panel) (for any instrument; names none), [`noctum-hesper-panel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-hesper-panel), [`noctum-selkie-panel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-selkie-panel) | hardware instruments (`#![no_std]`) |
| Desktop host | [`noctum-desktop-core`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-desktop-core) | desktop only |
| Desktop instruments | [`noctum-desktop-hesper`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-desktop-hesper), [`noctum-desktop-selkie`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-desktop-selkie), [`noctum-desktop-talos`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-desktop-talos) | desktop only |
| Desktop app | [`noctum-desktop`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-desktop) | desktop only |

```mermaid
flowchart TD
    Core["noctum-core<br/>sound parts"]
    Prophet["noctum-hesper<br/>instrument"]
    Selkie["noctum-selkie<br/>instrument"]
    Talos["noctum-talos<br/>instrument"]
    DCore["noctum-desktop-core<br/>desktop host"]
    DRev2["noctum-desktop-hesper<br/>Hesper in the app"]
    DSelkie["noctum-desktop-selkie<br/>Selkie in the app"]
    DTalos["noctum-desktop-talos<br/>Talos in the app"]
    App["noctum-desktop<br/>desktop app"]
    FW["hardware firmware<br/>noctum-micro, noctum"]
    Panel["noctum-hesper-panel<br/>Hesper front panel UI"]
    SelkiePanel["noctum-selkie-panel<br/>Selkie front panel UI"]
    PanelParts["noctum-panel<br/>front panel for any instrument"]
    Prophet --> Core
    Selkie --> Core
    Talos --> Core
    PanelParts --> Core
    Panel --> PanelParts
    Panel --> Prophet
    SelkiePanel --> PanelParts
    SelkiePanel --> Selkie
    FW --> Panel
    App --> DRev2
    App --> DSelkie
    App --> DTalos
    App --> DCore
    DRev2 --> Prophet
    DRev2 --> DCore
    DSelkie --> Selkie
    DSelkie --> DCore
    DTalos --> Talos
    DTalos --> DCore
    FW --> SelkiePanel
    FW --> Selkie
    FW --> Prophet
    Protocol["noctum-protocol<br/>preset format"]
    Protocol --> Core
    Prophet --> Protocol
    Selkie --> Protocol
    Parallel["noctum-parallel<br/>worker pool (host)"]
    Parallel --> Core
    FW -.-> Parallel
    DCore --> Parallel
    DRev2 --> Parallel
```

`noctum-desktop-core` depends on no instrument; `noctum-desktop-hesper`,
`noctum-desktop-selkie` and `noctum-desktop-talos` each join it to one. `noctum-desktop` is the only crate
that knows every instrument of the desktop app. The instruments know neither it
nor each other.

[`noctum-protocol`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-protocol) is the `no_std` preset format.
It depends only on `noctum-core`; each instrument uses it for its own programs.

[`noctum-analysis`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-analysis) is a host-only library beside the
layers: it depends on no other crate here, and the desktop host and the tools
use it to measure audio.

[`noctum-parallel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-parallel) is a host-only (`std`) library
beside the layers too: a worker pool that runs the render chains of any engine
that implements `noctum_core::jobs::PhasedEngine` on several threads, with core
pinning and `SCHED_FIFO` for the workers. It depends only on `noctum-core` and
names no instrument; hosts (the Mini firmware and the desktop app) join it
to an instrument.

Beside these are the host-only tools. They depend on the sound parts and the
instruments, and nothing depends on them:

| Crate | Purpose |
| --- | --- |
| [`noctum-tools`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-tools) | Performance and measurement binaries |
| [`noctum-capture`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-capture) | Drives an external synth over MIDI, records it, and extracts oscillator cycles. See [`characterise-a-synth.md`](https://github.com/chris-zen/noctum-synth/blob/main/noctum-capture/docs/characterise-a-synth.md) |
| [`noctum-research`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-research) | Oscillator experiments and reference models |

Firmware for the hardware platforms is under
[`hardware/`](https://github.com/chris-zen/noctum-synth/tree/main/hardware), outside the workspace. The Daisy one has its
own host helpers in
[`tools-host`](https://github.com/chris-zen/noctum-synth/tree/main/hardware/daisy/firmware/tools-host).

## Which crate do I change?

| I want to change… | Crate |
| --- | --- |
| An oscillator, a filter, an effect's DSP block, the arpeggiator | `noctum-core` |
| A Hesper parameter, patch, MIDI mapping, sequencer, voice, or effect choice and knob mapping | `noctum-hesper` |
| A Selkie parameter, patch, macro law or voice | `noctum-selkie` |
| A Talos drum model's knobs, voice or kit | `noctum-talos` |
| What is on Hesper's pages, its special knobs, and its views of layers, mod matrix and sequencer | `noctum-hesper-panel` |
| What is on Selkie's pages, its model drawings and its mod matrix view | `noctum-selkie-panel` |
| How any front panel works, looks and reads: moving between views and pages, patch browser, canvas, widgets, status bar, what a detent is worth, units | `noctum-panel` |
| A board's own settings pages (choices, text, buttons, a QR code) on that screen | the board's firmware describes them as data; `noctum-panel` draws them with the `settings` feature |
| Quadrature, debouncing, acceleration, long press | `noctum-panel` (`encoders`) |
| The Micro's screen bus, pins, and each instrument's screen task | [`hardware/daisy/firmware/src/ui`](https://github.com/chris-zen/noctum-synth/tree/main/hardware/daisy/firmware/src/ui) |
| Audio devices, MIDI ports and their settings, patches and history, knobs and MIDI learn, the pattern editor and transport bar, the config folder, the MCP transport, what a tool can ask of an instrument (`McpOp`) | `noctum-desktop-core` |
| A Hesper panel in the app, what the sequencer views ask of Hesper, its own settings, or what an MCP tool does to it | `noctum-desktop-hesper` |
| Selkie's panel, its controllers, or its patches in the app | `noctum-desktop-selkie` |
| Talos's panel, pads, controllers or programs in the app | `noctum-desktop-talos` |
| The window, its top bar and status bar, selecting an instrument, which one the MIDI inputs play, the order of a frame, an MCP tool with its arguments and description, the command line | `noctum-desktop` |
| How audio is analysed (spectra, pitch, separation) | `noctum-analysis` |
| How render jobs are spread over threads, pinned or prioritised | `noctum-parallel` |
| The records of the preset format | `noctum-protocol`; an instrument's own messages are filled in its crate |
| Timing or measurement tools | `noctum-tools` |
| Firmware for Daisy, Orange Pi or Raspberry Pi | `hardware/` |

`noctum-core` and the instruments also use
[`noctum-placement`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-placement), two attributes that mark the code
with an audio deadline. Mark a new per-sample function with `#[audio_rate]`, and
a new control-rate one with `#[control_rate]`, so that firmware can put it in
fast memory.

An instrument keeps the audio thread's work in one engine. To use more than one
core, Hesper's engine splits a period into phases (a sequencer plan, then voice
and effects chains per segment) and leaves the threads to a runner: the engine
crate stays `no_std`, and the runner that owns threads is a host crate
(`noctum-parallel`). The API is in [Phased Rendering](phased-rendering.md), and
how Hesper cuts a period in
[Rendering a period](../instruments/hesper/engine-architecture.md#rendering-a-period).

## Where things go

- [Shared Parts](shared-parts.md) says what is shared and what is not shared
  yet. [Adding an Instrument](adding-an-instrument.md) says how to add an
  instrument, also to the desktop app.
- The config folder layout is described once, in the
  [desktop application](../../guide/apps/desktop.html#where-files-are-kept).
- Tests and the stack size they need are in
  [`noctum-hesper`'s README](https://github.com/chris-zen/noctum-synth/blob/main/noctum-hesper/README.md#tests-and-benchmarks);
  commands are in [Development Workflow](development.md).
