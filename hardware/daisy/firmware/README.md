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
| Chimera | [`src/bin/chimera-micro.rs`](src/bin/chimera-micro.rs), [`src/chimera/`](src/chimera) → `make chimera` |

## Chimera

`chimera-micro` is a firmware of its own for
[Chimera](../../../synth-chimera): mono, at 48 kHz, from USB MIDI to the codec
and USB audio, with the [front panel](#front-panel)'s screen and encoders. From
`hardware/daisy/`:

| Command | Does |
| --- | --- |
| `make chimera` | Builds it, loads it with a debug probe and runs it |
| `make chimera CHIMERA_STORAGE=write` | The same, and it may store user patches in the flash |
| `make build-chimera`, `make check-chimera` | Builds, or only compiles |
| `make layout-chimera` | What its code in fast memory calls outside it |
| `make self-test-chimera` | Runs it on the board and lets it check itself |
| `make test-chimera` | The tests of `src/chimera` that run on the computer |

**It leaves the installed firmware alone.** The probe loads it into RAM, so the
Rev2 firmware and its programs stay, and are back after the next power-up. It
only reads the QSPI flash, unless built with `CHIMERA_STORAGE=write`. The build fails
if anything would be loaded elsewhere, or if code that writes to the flash is linked
without that (`check-layout --standalone`). There is no image for the bootloader.

**MIDI.** The computer sees `Chimera (development)`, `0xC0DE:0xCAFF`. It listens
to all channels and reads messages [as the desktop
app](../../../synth-desktop-chimera/README.md#midi) with its default
controllers. Program Change picks a program of the bank: 0 is the factory, with
programs 0 to 32, and 1 the user's, with 128 slots. Bank Select is controller 0 or 32.
The SysEx message `F0 7D 43 48 01 slot F7` stores the sound in a user slot, under
the name of the program it was made from. MIDI clock is followed
from its first tick until half a second passes without one. When the USB bus falls
silent, since the cable is out or the computer sleeps, all notes are released.

**Sequences.** A factory program comes with its
[sequence](../../../synth-chimera/README.md#factory-patches). Play in the patches
view, or MIDI Start, runs it, and keys transpose it; the rows of an arpeggio run
while it plays. Play stays on from program to program. MIDI Start and Stop work
with and without MIDI clock: after a Start with no tick within 100 ms, the
sequence plays at the patch's tempo. A user patch has no sequence, so neither has
a factory sound once it is saved.

**The screen and encoders** are those of the [front panel](#front-panel), wired
the same way, and show [`synth-chimera-panel`](../../../synth-chimera-panel):
the pages of parameters, the mod matrix and the patches, factory and user. Without
a panel connected the firmware runs the same.

- What the encoders change goes into the queue that MIDI uses, and the screen
  shows what MIDI changes.
- **Save** and **Init** are in the patches view of a build that can write:
  `CHIMERA_STORAGE=write`, and the self-test. Save puts the sound that plays into
  the user slot under the cursor, which is then the program that plays. A build
  that only reads offers neither.
- The MIDI channel cannot be chosen: MIDI Ch shows Omni.
- Source on CLOCK is Off (the patch's tempo) or Slave. MIDI clock that starts
  makes it Slave by itself, and half a second without it Off again.
- While a save erases a sector, the screen stands still for up to 0.3 s. Turns of
  the encoders wait, up to 32 of them.

**From MIDI and the panel to audio** there is one queue, in order. Positions of a wheel or a knob
that follow each other are merged. A block takes only as many events as leave time for
the dearest rendering there is, and a program change starts a block. While the queue
is nearly full the USB reader waits, and the computer with it. If audio stands still for 5 s, messages are lost, and
then all notes are released at that place, so none hangs.

**User patches** ([`src/chimera/storage/`](src/chimera/storage)) are in `0x540000`
to `0x5D0000` of the QSPI flash, apart from everything the Rev2 firmware and its
tools use; [`src/flash.rs`](src/flash.rs) has the map, and the build fails if two parts
overlap. At start they are all read into RAM, so a program change does not wait for
the flash and keeps its place between the notes.

- Nothing is written at start. The first save or, two seconds after it, the first
  program change makes the store. The last program comes back at the next start.
- A patch has a sector of 4 KiB to itself, with a version, a number that counts up
  and checksums. Its next version goes to another sector, so a power cut leaves
  the old one or the new one.
- A sector is erased only if it has a valid header of ours, or if the journal says
  that we were about to rewrite it. A sector with anything else in it is passed over;
  if that is the journal's place, saves are refused.
- Writing is a task of the thread, below audio and USB. A save takes 5 ms into an
  empty sector and up to 0.3 s if it has to erase. The slot plays the new sound at
  once. Four saves can wait; only a fifth holds up the MIDI behind it. If one fails,
  the log says so, the slot has the old patch again, and the screen marks the sound
  as edited.

The tests cut power in every operation of a save, in 30 ways each. **It has never written
to a real flash chip.** To try that, copy the flash first, and keep the copy
somewhere outside this folder too; the board needs a USB cable for MIDI:

```sh
make flash-dump                              # flash-dumps/flash-<CRC-32>.bin, 8 MiB
make chimera CHIMERA_STORAGE=write
# In another terminal, from the root of the repository:
cargo run --release -p synth-capture --bin micro-stress -- chimera-save --program 3 --device Chimera
```

Save in the patches view does the same without the computer. The log says
`saved user patch 3`. After `make chimera` again it says `1 user
patches`, and `micro-stress program --bank 1 --program 3` plays it.

`make flash-dump` again shows whether anything else changed. It checks the copy
against the checksum that the board computed, and never writes over an earlier one:
a flash with other contents gets another name. To bring a copy back, all but the
bootloader, start the bootloader's DFU mode and write it from `0x40000` on. **This has
not been tried**:

```sh
dd if=flash-dumps/flash-<CRC-32>.bin of=target/restore.bin bs=4096 skip=64
dfu-util -a 0 -s 0x90040000:leave -D target/restore.bin -d ,0483:df11
```

**The self-test** sends MIDI into the firmware's own decoder, with the codec
silent: every factory patch, 20,000 messages at full speed, the same under an
arpeggio, a new program every
20 ms with all knobs moving, bursts with program changes after a quiet time, All
Sound Off, MIDI clock, and 150 saves under a held
chord. Then it puts inputs where the encoders do: a knob turned and saved, Init,
and every view, tab, list and the menu under the heaviest factory patch, while the
screen draws. Saves go to a simulated flash in SDRAM that is as slow as the chip can be; the real
one is only read. It logs load, peak, stack and frames drawn, and `make` fails if a block is late or takes more than 8,000 cycles a sample, a
note hangs, less than a quarter of the stack stays free or the real flash has
changed. It needs no USB cable.

With a USB cable,
[`micro-stress`](../../../synth-capture/src/bin/micro-stress.rs) plays it from the
computer and records its USB audio:

```sh
make chimera CHIMERA_FEATURES=fast-math,wide-1,voice-block-1,voice-packs-1,filter-ota-lite,engine-analog-rev2,reverb-fdn8,chimera,screen,chimera-silent-codec,diagnostics
cargo run --release -p synth-capture --bin micro-stress -- release-flood --device Chimera
```

`chimera-silent-codec` keeps the speakers quiet; `diagnostics` logs load and stack
every 10 s. Without `screen` in that list, the firmware has no front panel.
Measured on 2026-12-27: see
[the performance guide](PERFORMANCE.md#chimera-firmware).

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

This section is about the Rev2 firmware; [Chimera](#chimera) has pages of its
own on the same hardware.

Without a panel connected the firmware runs the same. The panel is built with
the `screen` feature, which all four profiles and `make chimera` turn on. Its code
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

The UI itself is [`synth-prophet-rev2-panel`](../../../synth-prophet-rev2-panel), which needs no hardware.
What does not depend on the instrument is in [`synth-panel`](../../../synth-panel),
and shows under the same paths:

| Module | Contents |
| --- | --- |
| `ui::panel` | What a firmware drives: inputs and synth state in, frames out |
| `ui::host` | What the firmware does for the panel |
| `ui::mirror` | Hands the playing program from the audio task to the screen |
| `ui::status` | What the audio, MIDI, USB and storage tasks report |
| `ui::nav` | What the encoders change. The state machine is shared; the page table, special knobs and own views are the Rev2's |
| `ui::views`, `ui::widgets`, `ui::draw` | What the screen looks like |
| `encoders` | Pin levels to inputs: quadrature, debouncing, spin, long press; apart from `ui` except for its `Input` type |

[`src/ui`](src/ui) holds what is this board's: `encoders`, the pin
sampling task, and `display` and `bus`, the screen and its SPI bus (ARM,
`screen` feature). The screen task is the instrument's, with the queues that it
fills: [`display/rev2.rs`](src/ui/display/rev2.rs) and
[`display/chimera.rs`](src/ui/display/chimera.rs). A task for another instrument
goes beside them: the linker script puts `ui::display` in D2 SRAM. The compiler
may move all of a task into the executor's poll function, which no rule matches;
Chimera's wraps its future to keep it in the module.

The screen task runs below audio and USB, on its own DMA stream. The encoders
are sampled a thousand times a second beside USB, so drawing loses no steps. The
audio task copies the program only when it changed and the screen has read the
last copy.

Decoding, navigation and drawing are tested on the computer (from the repository
root):

```bash
cargo test -p synth-panel --all-features
cargo test -p synth-prophet-rev2-panel
```

### Test card

`cargo run --release -p noctum-micro --features screen --bin display-test` (from `hardware/daisy`)
shows a test card without the synth. It also reads the controller ID if SDO is
wired to D9.
