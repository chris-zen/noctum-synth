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

A 3.2" 320×240 ILI9341 SPI panel (LCDWiki MSP3218) shows a status bar:

- the model;
- left and right output level meters, 3 dB a segment up to full scale;
- `CPU`, the share of the audio block's time taken by the worst block of the
  last half second (yellow from 80 %, red from 95 %);
- `AUDIO`, green while a program on the computer records the USB audio;
- `MIDI`, green once the computer has set up USB MIDI, yellow on messages;
- running voices out of the model's voices.

Without a panel connected the firmware runs the same. The screen is built with
the `screen` feature, which the Micro 1, 3, 4 and 6 targets turn on. It adds
about 30 KB to the image. A plain `cargo build` leaves it out.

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
