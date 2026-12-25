# Noctum Micro firmware

Hardware firmware for Daisy Seed 1.1. Package name: `noctum-micro`.

- Instrument specs: [Micro 6](../../../docs/src/products/micro-6.md),
  [Micro 4](../../../docs/src/products/micro-4.md),
  [Micro 1](../../../docs/src/products/micro-1.md)
- Build, flash, feature flags, diagnostics, and profiling: see the
  [Daisy Seed](../../../docs/src/platforms/daisy.md) hardware guide

Timing boundaries, profiler counters, benchmark modes, and comparison commands:
[Performance measurement guide](PERFORMANCE.md). Read this before performance work.

Profiles (`micro-1`, `-3`, `-4`, `-6`): [Makefile](../Makefile). Filter defaults: [`src/model.rs`](src/model.rs).

| Piece | Location |
| --- | --- |
| On-target factory-bank layout + flash | [`tools-micro/`](tools-micro) |
| Host compress and screen pictures | [`tools-host/`](tools-host) |
| Factory bench | `bench-factory-banks` → `make bench-factory-banks-<profile>` |

## Front panel

A 3.2" 320×240 ILI9341 SPI panel (LCDWiki MSP3218) and five EC11 encoders: four
in a row under the screen change what is above them, and a control encoder moves
around.

A status bar always shows:

- the model;
- left and right output level meters, 3 dB a segment up to full scale;
- `CPU`, the share of the audio block's time taken by the worst block of the
  last half second (yellow from 80 %, red from 95 %);
- `AUDIO`, green while a program on the computer records the USB audio;
- `MIDI`, green once the computer has set up USB MIDI, yellow on messages;
- running voices out of the model's voices.

Below it are the patches, the layers, the parameter tabs, the mod matrix and the
sequencer, showing the program that is playing, with changes from MIDI and
program loads.

Without a panel connected the firmware runs the same. The panel is built with
the `screen` feature, which all four profiles turn on. Its code
runs from D2 SRAM, outside the 480 KiB the bootloader copies; see
[the memory layout](../../../docs/src/platforms/daisy.md#memory-layout). A plain
`cargo build` leaves it out.

### Wiring

The connections are in [SCREEN.md](SCREEN.md) and [ENCODERS.md](ENCODERS.md).

### Using it

- Holding the control encoder opens the view menu; turn to choose, push to open.
  Layers is left out on builds with one layer.
- Turning it moves through the tabs of the parameters and the rows of the pattern,
  and the cursor of the patches, where a push loads the program. Pushed and
  turned, it jumps between sections of parameter tabs.
- On the mod matrix it moves the cursor over the eight free routes and the five
  fixed sources. The value encoders set source, destination and amount of the
  route under it. Pushing the first switches the route on or off; pushing the
  last clears it, which cannot be undone.
- A value encoder changes what is above it. Its switch flips on release, and only
  if the encoder was not turned meanwhile.
- Spinning a value encoder moves a wide range two or five steps a detent; lists
  and short ranges stay at one. Pushed and turned, it moves one step a detent
  however fast, and a tenth of one on frequencies and envelope times.

The encoders change the program that is playing; nothing saves it yet. The MIDI
channel shows Omni and cannot be changed, and polyphonic step editing is not on
the screen.

### Code

The UI itself is [`synth-prophet-rev2-panel`](../../../synth-prophet-rev2-panel), which needs no hardware:

| Module | Contents |
| --- | --- |
| `ui::panel` | What a firmware drives: inputs and synth state in, frames out |
| `ui::host` | What the firmware does for the panel |
| `ui::mirror` | Hands the playing program from the audio task to the screen |
| `ui::status` | What the audio, MIDI, USB and storage tasks report |
| `ui::nav` | What the encoders change: state machine and page table |
| `ui::views`, `ui::widgets`, `ui::draw` | What the screen looks like |
| `encoders` | Pin levels to inputs: quadrature, debouncing, spin, long press; apart from `ui` except for its `Input` type |

[`src/ui`](src/ui) holds what is this board's: `encoders`, the pin
sampling task, and `display` and `bus`, the screen task and its SPI bus (ARM,
`screen` feature).

The screen task runs below audio and USB, on its own DMA stream. The encoders
are sampled a thousand times a second beside USB, so drawing loses no steps. The
audio task copies the program only when it changed and the screen has read the
last copy.

Decoding, navigation and drawing are tested on the computer (from the repository
root):

```bash
cargo test -p synth-prophet-rev2-panel
```

### Test card

`cargo run --release -p noctum-micro --features screen --bin display-test` (from `hardware/daisy`)
shows a test card without the synth. It also reads the controller ID if SDO is
wired to D9.
