# Noctum Micro firmware

Hardware firmware for Daisy Seed 1.1. Package name: `noctum-micro`.

- Instrument specs: [Micro 6](../../../docs/src/products/micro-6.md),
  [Micro 4](../../../docs/src/products/micro-4.md),
  [Micro 1](../../../docs/src/products/micro-1.md)
- Build, flash, feature flags, diagnostics, and profiling: see the
  [Daisy Seed](../../../docs/src/platforms/daisy.md) hardware guide

Timing boundaries, profiler counters, benchmark modes, and comparison commands:
[Performance measurement guide](PERFORMANCE.md). Read this before performance work.

Model feature sets: [Makefile](../Makefile). Filter defaults: [`src/model.rs`](src/model.rs).

| Piece | Location |
| --- | --- |
| On-target factory-bank layout + flash | [`tools-micro/`](tools-micro) |
| Host compress | [`tools-host/`](tools-host) |
| Factory bench | `bench-factory-banks` → `make bench-factory-banks-micro-*` / `bench-factory-banks-pass-*` |

## Screen

A 3.2" 320×240 ILI9341 SPI panel (LCDWiki MSP3218) shows a status bar: whether
a program on the computer is recording the USB audio, whether it has set up USB
MIDI (the dot flashes on messages), and how many voices are running. Without a
panel connected the firmware runs the same.

The screen is built with the `screen` feature, which the Micro 1, 3, 4 and 6
targets turn on. It adds about 30 KB, and Micro 4 has only a few KB of the
480 KB boot window left with it, too few to add `diagnostics`. A plain
`cargo build` leaves the screen out.

| Screen | Daisy | Physical pin |
| --- | --- | --- |
| VCC | 3V3 Digital | 38 |
| GND | DGND | 40 |
| CS | D7 | 8 |
| RESET | D5 | 6 |
| DC | D6 | 7 |
| SDI (MOSI) | D10 | 11 |
| SCK | D8 | 9 |
| LED (backlight) | D4 | 5 |

The code is in [`src/ui`](src/ui) and the drawing in
[`synth-micro-ui`](../../../synth-micro-ui). The screen task runs below audio
and USB, on its own DMA stream.

`cargo run --release -p noctum-micro --features screen --bin display-test` (from `hardware/daisy`)
shows a test card without the synth. It also reads the controller ID if SDO is
wired to D9.
