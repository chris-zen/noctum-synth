# Daisy Seed

How to build, flash and debug Noctum on the Daisy Seed 1.1. The chip is an
STM32H750IBK6: one Cortex-M7 core at 480 MHz. The firmware is the `noctum-micro`
crate under `hardware/daisy/`.

## What you need

- Rust 1.93 or newer, with the target for the chip:
  ```sh
  rustup target add thumbv7em-none-eabihf
  ```
- [flip-link](https://github.com/knurling-rs/flip-link). It puts the stack below
  the program's data, so a stack that grows too far stops the program at once
  instead of silently overwriting that data:
  ```sh
  cargo install flip-link
  ```
- `arm-none-eabi-objcopy` (from arm-none-eabi-binutils), to make upload files.
- A Daisy Seed 1.1 with the official Daisy bootloader on it.

To get the program onto the board you need one of:

- [probe-rs](https://probe.rs/) and a debug probe. This also shows the logs.
- `dfu-util` and a USB cable.

## Build and run

There is one *profile* for each instrument:

| Profile | Voices | Sound runs at | Stack and Split | Oscillator | Reverb |
| --- | --: | --- | --- | --- | --- |
| [`micro-1`](../../guide/hardware/micro.html) | 1 | 48 kHz | one layer plays | Analog | FDN 8 |
| `micro-3` | 3 | 32 kHz | one layer plays | Fast | FDN 8 |
| [`micro-4`](../../guide/hardware/micro.html) | 4 | 24 kHz | two layers of 2 voices | Analog | FDN 8 |
| [`micro-6`](../../guide/hardware/micro.html) | 6 | 24 kHz | two layers of 3 voices | Fast | FDN 4 |

All four use the Analog OTA Lite filter, send 48 kHz audio out, and drive the
front panel screen. `micro-6` is the default model.

With a debug probe attached, `make` and the profile name builds the firmware,
flashes it and runs it:

```sh
cd hardware/daisy
make micro-4
```

Other things you can do with a profile:

| Command | What it does |
| --- | --- |
| `make build-micro-4` | Builds only |
| `make check-micro-4` | Checks that it compiles |
| `make image-micro-4` | Makes the two files for a USB upload |
| `make layout-micro-4` | Shows how full the fast memory is, and what its code calls outside it |
| `make bench-dsp-micro-4` | Times a fixed set of test sounds |
| `make bench-dsp-profile-micro-4` | The same, and times each part of the sound engine |
| `make bench-factory-banks-micro-4` | Times all factory programs |

`make` on its own lists the profiles and commands.

### Selkie

`make selkie` builds and runs [Selkie](../../guide/instruments/selkie/overview.html)
instead, with a debug probe. It runs from RAM and only reads the flash: the
installed firmware and your programs are back after the next power-up. It plays
from USB MIDI and has pages of its own on the front panel's screen and encoders.
`make selkie SELKIE_STORAGE=write` lets it
store patches in a part of the flash that nothing else uses. More in the
[firmware README](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/README.md#selkie).

### Upload over USB, without a probe

```sh
cd hardware/daisy
make image-micro-4     # writes two files into target/image/micro-4/
```

Put the Daisy in the Daisy bootloader's DFU mode: press RESET, or plug the
board in, and upload within about 2 seconds, or press BOOT in that time to make
it wait. `dfu-util -l` must list `@Flash /0x90000000/…`. Holding BOOT while
releasing RESET starts the chip's own ROM bootloader instead, which lists only
`@Internal Flash /0x08000000/…` and cannot write the QSPI flash. If the board
does not show up, unplug and replug it. Upload both files, in this order:

```sh
cd target/image/micro-4
dfu-util -a 0 -s 0x90500000 -D noctum-micro-d2.bin -d ,0483:df11
dfu-util -a 0 -s 0x90040000:leave -D noctum-micro.bin -d ,0483:df11
```

The two files belong together. If they come from different builds, the firmware
stops at start-up and says so in the log.

## Feature flags

A profile is one line in `hardware/daisy/Makefile`:

```make
FEATURES_micro-4 = fast-math,wide-2,voice-block-2,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog,reverb-fdn8,screen
```

Every `FEATURES_<name>` variable is a profile and gets all the commands above.
To try your own mix, pass the line on the command line. You do not have to edit
the file:

```sh
make my-synth FEATURES_my-synth=fast-math,wide-4,voice-block-4,voice-packs-1,downsampling,filter-ota-lite,engine-analog,reverb-fdn8,screen
```

`my-synth` here is a four-voice synth with one layer. To build it without running
it, use `make build-my-synth` with the same `FEATURES_my-synth=...`.

The list must be complete: the Makefile turns off Cargo's default features.
Those defaults are Micro 6, so a plain `cargo build --release -p noctum-micro`
builds the same as `make build-micro-6`.

### Voices

The voices are split into **voice blocks**. A block is a group of voices that the
processor computes together.

- `voice-block-N` sets how many voices are in one block.
- `voice-packs-N` sets how many blocks there are.
- **The number of voices is the two multiplied.** `voice-block-3` with
  `voice-packs-2` gives 6 voices.
- `wide-N` sets how many voices of a block go through the code side by side
  (the number of *lanes*).

The block has to divide evenly into lanes:

| Voices in a block | Allowed lanes |
| --- | --- |
| `voice-block-1` | `wide-1` |
| `voice-block-2` | `wide-1`, `wide-2` |
| `voice-block-3` | `wide-1`, `wide-3` |
| `voice-block-4` | `wide-1`, `wide-2`, `wide-4` |

The number of blocks can be `voice-packs-1`, `-2`, `-3`, `-4`, `-6` or `-8`.

This chip cannot do floating-point arithmetic on several voices in one
instruction, so more lanes do not mean less arithmetic. They save the work that
is repeated for every block, which turns out to be a lot. The catch: a block
always computes all its voices, even silent ones. So bigger blocks are cheaper
with many notes held and dearer when the synth is idle.

`layers-2` gives Stack and Split programs two layers. Each layer takes half of
the blocks and has its own effect, so the number of blocks must be even. Without
it, only one layer of such a program plays.

### What to choose

| Group | Rule | Choices |
| --- | --- | --- |
| Maths | keep it on | `fast-math`: faster, slightly less exact maths. Required by `wide-2` and `wide-3` |
| Lanes | exactly one | `wide-1`, `wide-2`, `wide-3`, `wide-4` |
| Voices per block | exactly one | `voice-block-1` to `voice-block-4` |
| Blocks | exactly one | `voice-packs-1`, `-2`, `-3`, `-4`, `-6`, `-8` |
| Layers | optional | `layers-2` |
| Sound rate | at most one | `downsampling` (24 kHz), `downsampling-3-2` (32 kHz), `downsampling-4-3` (36 kHz). With none, 48 kHz. The output is always 48 kHz |
| Filter | exactly one | `filter-ota-lite`, `filter-transistor-ladder`, `filter-ota-cascade`, `filter-state-variable`, `filter-cascaded-svf`, `filter-pass-through` (no filter, for measuring) |
| Oscillator | exactly one | `engine-analog`, or `engine-analog-fast` which costs less |
| Reverb | at most one | `reverb-fdn4`, `-fdn8`, `-fdn16`, `-plate`, `-hall`, `-spring`, `-convolution`. With none, a Schroeder reverb |
| Front panel | optional | `screen` |
| Debugging | optional | `diagnostics` (logs and overrun warnings), `audio-profiling` (timing of each part of the engine) |
| Other | optional | `oscillator-polyblep` (another anti-aliasing method), `usb-audio-test-tone` (sends a 1 kHz tone over USB), `usb-audio-raw-test` (raw USB interface, for debugging) |

Not every allowed mix is useful. It may need more processor time than there is,
and then the sound breaks up. Or it may not fit in memory, and then the build
fails when linking. Time a new mix with the benchmark commands before trusting
it.

The number of voices also sets how often envelopes and LFOs are updated
(`firmware/src/model.rs`).

### Choosing the reverb

A program that uses the Reverb effect gets whichever reverb the profile names.
Only one can be built in, because all of them together are too big. To compare
another with the one in Micro 4:

```sh
make my-reverb FEATURES_my-reverb=fast-math,wide-2,voice-block-2,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog,reverb-plate,screen
```

`reverb-convolution` is only for listening: its tail is cut to 0.3 s, it needs
so much processor time that busy programs glitch, and it does not work at all on
Micro 1. Cycles per DSP sample of one layer's effect section, of 20,000 on Micro 4 and
10,000 on Micro 1:

| Reverb | Micro 4 (24 kHz) | Micro 1 (48 kHz) |
| --- | --: | --: |
| Effect disabled | 54 | 54 |
| FDN 4 | 704 | 795 |
| Spring | 1,059 | 1,094 |
| Plate | 1,287 | 1,378 |
| FDN 8 | 1,299 | 1,376 |
| Schroeder | 1,373 | 1,375 |
| Hall | 1,573 | 1,663 |
| FDN 16 | 2,590 | 2,661 |
| Convolution, 0.3 s response | 7,984 | 15,140 |

## Memory layout

### The memories of the board

The closer a memory is to the processor core, the faster and the smaller it is.

| Memory | Size | Address | What it is like | What we keep there |
| --- | --: | --- | --- | --- |
| ITCM | 64 KiB | `0x00000000` | Wired straight to the core. Full core speed, always the same timing. Meant for code. The DMA controllers we use cannot reach it | The code that computes each audio sample |
| DTCM | 128 KiB | `0x20000000` | The same, for data | All variables, including the synth engine itself, and the stack |
| Instruction and data caches | 16 KiB each | none | The core keeps copies of recently used code and data here by itself. Very fast when the copy is there, slow when it is not | Managed by the hardware |
| AXI SRAM | 512 KiB | `0x24000000` | Large on-chip memory at half the core speed, used through the caches | The rest of the program and its constants |
| D2 SRAM | 288 KiB | `0x30000000` | On-chip memory next to the peripherals, one bus further from the core | First 32 KiB: buffers for audio, USB and screen transfers, not cached. Remaining 256 KiB: code that has no deadline |
| D3 SRAM | 64 KiB | `0x38000000` | Stays powered in the chip's low-power modes | Nothing |
| Backup SRAM | 4 KiB | `0x38800000` | Keeps its contents on a backup battery | Nothing |
| Internal flash | 128 KiB | `0x08000000` | Keeps its contents without power | The Daisy bootloader |
| SDRAM | 64 MiB | `0xC0000000` | A separate chip on the Daisy. Very large, much slower than on-chip memory, used through the data cache | Delay and reverb buffers |
| QSPI flash | 8 MiB | `0x90000000` | A separate chip on the Daisy. Keeps its contents without power. The slowest, and it must be erased before writing | The firmware, your programs, and the factory bank for benchmarks |

A *DMA controller* moves data between memory and a peripheral while the core does
other work. It does not look at the data cache, so its buffers are in a part of
D2 SRAM that is never cached.

### What happens at power-up

1. The bootloader, in internal flash, copies the firmware from QSPI flash into
   AXI SRAM and starts it.
2. The firmware copies the audio code into ITCM.
3. The code for D2 SRAM is read from QSPI flash, and checked to be from the same
   build.

With a debug probe there is no step 1 from QSPI: the probe writes the program,
including the D2 code, straight into AXI SRAM.

The bootloader copies at most 480 KiB. That is why some code is kept in a second
file: it does not count towards those 480 KiB.

### What goes where

`firmware/memory-bootloader-sram.x` decides it.

- **ITCM:** the functions marked `#[audio_rate]` or `#[control_rate]` in the
  source, plus a few maths and memory-copy routines from other libraries. Selkie's
  builds add four functions of `libm` (`firmware/build.rs`).
- **D2 SRAM:** drawing the screen, storing programs, and reading SysEx. These are
  chosen by module name. Nothing the audio code calls may be here.
- **AXI SRAM:** everything else.

With a large filter (`filter-transistor-ladder`, `filter-state-variable`,
`filter-ota-cascade`, `filter-cascaded-svf`) or three or four voices in a block,
the audio code does not all fit in ITCM. The `#[control_rate]` functions then
stay in AXI SRAM.

### Marking new code

The attributes come from the `noctum-placement` crate:

```rust
use noctum_placement::audio_rate;

#[audio_rate]
pub fn next(&mut self, input: f32) -> f32 {
    // runs for every sample
}
```

Mark what runs for every sample or block with `#[audio_rate]`, and envelope, LFO
and modulation updates with `#[control_rate]`. Renaming or moving a marked
function changes nothing. A small function that the compiler inlines goes with
its caller and needs no mark. On a computer the attributes do nothing.

### The layout check

Every `make build-<profile>` ends with a check of the finished firmware. The
build fails if:

- audio code can call something in D2 SRAM;
- a module-name rule for D2 SRAM matches nothing, usually after a rename;
- front panel code that no such rule matches is outside D2 SRAM, usually because
  its module is new. The modules that audio and encoder tasks call belong outside;
- ITCM is nearly empty.

It cannot know that a new function should have been marked. Look for that with
`make layout-<profile>`, which lists what ITCM code calls outside ITCM. Note
on/off and error handling are expected there. Something that runs for every
sample is not.

A plain `cargo build` skips the check. It also keeps full source paths in the
panic messages, which makes the image several KB larger: use `make` for Micro 6.

### How full it is

Measured in December 2026:

| | Room | `micro-1` | `micro-3` | `micro-4` | `micro-6` |
| --- | --: | --: | --: | --: | --: |
| Firmware image | 480 KiB | 347 KiB | 383 KiB | 371 KiB | 390 KiB |
| ITCM code | 64 KiB | 43 KiB | 48 KiB | 53 KiB | 47 KiB |
| DTCM variables | 128 KiB | 52 KiB | 55 KiB | 62 KiB | 65 KiB |
| DTCM left for the stack | | 76 KiB | 73 KiB | 66 KiB | 63 KiB |
| D2 transfer buffers | 32 KiB | 14 KiB | 14 KiB | 14 KiB | 14 KiB |
| D2 code | 256 KiB | 118 KiB | 118 KiB | 118 KiB | 118 KiB |
| SDRAM delay buffers | 64 MiB | 375 KiB | 250 KiB | 375 KiB | 375 KiB |

How much of the stack is used only shows on a board. The last measurement, of an
earlier build that left 48 to 50 KiB for it on Micro 4 and Micro 6, found less than
a quarter free at start-up. These builds have not been measured.

Selkie with its screen, which the probe loads into RAM, measured on 2026-12-27:

| | Room | Selkie |
| --- | --: | --: |
| Image, without the D2 code | 480 KiB | 355 KiB |
| Image and D2 code | 512 KiB | 414 KiB |
| ITCM code | 64 KiB | 60 KiB |
| DTCM variables | 128 KiB | 30 KiB |
| Stack used at start-up, of what is left | 96 KiB | 42 KiB |
| D2 transfer buffers | 32 KiB | 14 KiB |
| D2 code | 256 KiB | 58 KiB |

### Inside the QSPI flash

| From | Holds |
| --- | --- |
| `0x000000` | Reserved for the bootloader |
| `0x040000` | The firmware image (`noctum-micro.bin`) |
| `0x0C0000` | Your programs and their index |
| `0x500000` | The D2 code (`noctum-micro-d2.bin`), 256 KiB |
| `0x540000` | Selkie patches, 576 KiB |
| `0x5D0000` | Nothing |
| `0x6DA000` | The factory bank for benchmarks, to the end |

The list that the build checks is in
[`firmware/src/flash.rs`](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/src/flash.rs).
`make flash-dump` copies the whole chip to a new file in `flash-dumps/` with a debug
probe, without writing to it.

These are positions inside the flash chip. Add `0x90000000` to get the address
`dfu-util` wants.

## Logs and debugging

Add `diagnostics` to a profile's features to get logs through the debug probe:

```sh
DEFMT_LOG=debug make my-debug FEATURES_my-debug=fast-math,wide-2,voice-block-2,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog,reverb-fdn8,screen,diagnostics
```

The firmware then logs parameter changes (`PARAM:`), full queues and audio
overruns. It writes a `PERF` warning when the audio work takes 85 % or more of
the time it has. Normal builds log very little.

Add `test-pattern` to check that the largest patterns fit and play. The
firmware then plays a pattern of six rows by 64 steps on both layers from SDRAM,
changes the program every ten seconds, and logs how much stack was used.

The board's LED flashes three times at full brightness after an audio overrun.
The audio then fades out, restarts by itself and fades back in.

## Measuring performance

Read the [performance measurement guide](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/PERFORMANCE.md)
first. It says exactly what is timed and how to compare two builds.

The audio code has 320,000 processor cycles to compute each block of sound.

### Test sounds

```sh
make bench-dsp-micro-4
```

This runs the engine alone, without audio hardware or USB, so results repeat
well. `make bench-dsp-profile-micro-4` also times each part of the engine; that
build is slower, so do not compare it with the normal one. To try another update
rate for envelopes and LFOs, add `BENCH_CONTROL_DIVISOR=2`.

### Factory programs

This plays a chord on all 512 programs of the Prophet Rev2 factory bank (six
notes on Micro 6, four on the others) and reports how long the blocks take.

The bank must be in the QSPI flash. Write it once:

```sh
cd hardware/daisy
make factory-banks-flash
make bench-factory-banks-micro-4
```

This needs the factory `.syx` file in `reference/prophet-rev2/factory-programs/`. It does
not touch your stored programs.

To see what the voices cost without a filter:

```sh
make bench-factory-banks-raw FEATURES_raw=fast-math,wide-4,voice-block-4,voice-packs-1,downsampling,filter-pass-through,engine-analog
```

## USB

**Audio.** When a program on the computer records from the Daisy, it gets the
stereo output, after effects, at 24 bits and 48 kHz. The Daisy's own audio clock
stays in charge and never waits for USB.

**MIDI.** The firmware uses the temporary USB identity `0xC0DE:0xCAFE`, for
development only. Before a public release:

1. Ask for a product ID under the [pid.codes](https://pid.codes) vendor ID
   `0x1209`.
2. Change `DEVELOPMENT_VID` and `DEVELOPMENT_PID` in the USB MIDI code.
3. Check the new identity on every supported operating system.

## Program storage

The flash holds 8 banks of 128 programs, each with both layers.

Choose a program with Bank Select (CC0 or CC32, values 0 to 7) and then Program
Change. Prophet Rev2 and Prophet '08 program SysEx messages save to the bank and
slot they name.

Saving is safe against a power cut:

- A program is first written to a spare 4 KiB block and checked. Only then does
  the slot point to it, and the old block becomes the new spare.
- The list of which block holds which program is kept twice. If both copies are
  damaged, the firmware rebuilds it from the blocks themselves.
- Writing happens in the background, never in the audio code.

For developers: programs are 3072-byte records. The two index copies are at
`0x0C0000` and `0x0C1000`, and 1025 program blocks fill `0x0C2000` up to
`0x4C3000`. Each block has its slot number, a generation count, two checksums
and a commit byte that is written last. Storage from before this format is
cleared, so those programs must be imported again.

## Tests

The Daisy workspace builds for the board by default. For tests on the computer,
name its target (shown here for Apple silicon):

```sh
cargo test -p noctum-micro --lib --target aarch64-apple-darwin
```

Tests of the board support crate run on the board:

```sh
cargo test -p embassy-daisy --features seed_1_1
```
