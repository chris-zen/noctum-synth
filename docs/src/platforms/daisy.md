# Daisy Seed

Build, flash, and debug guide for the Daisy Seed 1.1 (STM32H750IBK6, Cortex-M7
at 480 MHz). The firmware crate is `noctum-micro` under `hardware/daisy/`.

## Prerequisites

- Rust 1.93 or newer with the `thumbv7em-none-eabihf` target:
  ```sh
  rustup target add thumbv7em-none-eabihf
  ```
- `arm-none-eabi-objcopy` (arm-none-eabi-binutils) for creating raw binaries
- [flip-link](https://github.com/knurling-rs/flip-link), the linker set in
  `hardware/daisy/.cargo/config.toml`. It puts the stack below `.data`/`.bss`,
  so a stack overflow faults at once instead of corrupting statics:
  ```sh
  cargo install flip-link
  ```
- A Daisy Seed 1.1 with the official bootloader installed

Optional:
- [probe-rs](https://probe.rs/) for flashing and RTT logging without DFU
- `dfu-util` for uploading via the Daisy bootloader

## Building

```sh
cd hardware/daisy
cargo build --release -p noctum-micro
```

Create the raw binary for DFU upload:

```sh
arm-none-eabi-objcopy -O binary \
  target/thumbv7em-none-eabihf/release/noctum-micro \
  noctum-micro.bin
```

## Feature flags

Features are additive. The default set is `fast-math`, `wide-4`,
`downsampling`, `filter-ota-lite`, and `reverb-fdn8` (Micro 4). Use
`--no-default-features` when selecting a different model:

| Model | Features |
| --- | --- |
| Micro 6 | `fast-math,wide-1,voice-block-1,voice-packs-6,layers-2,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4` |
| Micro 4 | `fast-math,wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn8` |
| Micro 1 | `fast-math,wide-1,voice-block-1,filter-transistor-ladder,engine-analog-rev2,reverb-fdn8` |

The `engine-*` features are `synth-prophet` features; the firmware forwards
them (`engine-analog-rev2` is `synth-prophet/engine-analog-rev2`).

| Feature | Effect |
| --- | --- |
| `fast-math` | Uses scalar `micromath` operations for the Cortex-M7 (default) |
| `wide-4` | Uses four-lane SIMD registers (default) |
| `wide-1` | Uses scalar registers; use instead of `wide-4` |
| `voice-block-4` | A voice block holds four voices (Micro 4; default); needs `wide-4` or `wide-1` |
| `voice-block-1` | A voice block holds one voice (Micro 1 and Micro 6); needs `wide-1` |
| `downsampling` | Runs DSP at 24 kHz and reconstructs 48 kHz output (default for four voices) |
| `filter-ota-lite` | Compiles Analog OTA Lite (Micro 4 and Micro 6; default) |
| `filter-transistor-ladder` | Compiles Transistor Ladder (Micro 1) |
| `filter-ota-cascade` | Compiles the full Analog OTA Cascade (cost comparison: `micro-4-ota`) |
| `filter-state-variable` | Compiles State Variable (cost comparison: `micro-4-svf`) |
| `filter-pass-through` | Compiles Pass Through (Raw) for oscillator-floor / voice-budget benches |
| `voice-packs-2` | Two `VoiceBlock` packs (2 voices with `wide-1` and `voice-block-1`) |
| `voice-packs-6` | Six `VoiceBlock` packs (Micro 6); sets control divisor 16 and a two-block layer switch |
| `layers-2` | Two layer engines for Stack and Split, half the packs each (Micro 6) |
| `reverb-fdn8` (default), `-fdn4`, `-fdn16`, `-plate`, `-hall`, `-spring`, `-convolution` | See [Choosing the reverb](#choosing-the-reverb) |
| `oscillator-polyblep` | Uses PolyBLEP anti-aliasing instead of the default BLEP |
| `diagnostics` | Enables RTT logging, MIDI debug output, and overrun warnings |
| `audio-profiling` | Enables DWT cycle-count profiling per DSP stage |
| `usb-audio-test-tone` | Substitutes USB audio with a 1 kHz reference tone (DAC unaffected) |
| `usb-audio-raw-test` | Exposes raw USB interface without UAC1 class claim (diagnostic only) |

Exactly one `filter-*` feature must be enabled (or the build fails). Model
defaults live in `firmware/src/model.rs` and are driven by these features.
Makefile targets `run-micro-4` / `run-micro-1` (and the matching
`bench-*-micro-*` targets) pass the feature sets above. Pass Through
factory-bank sweeps: `bench-factory-banks-pass-1`,
`bench-factory-banks-pass-2`, `bench-factory-banks-pass-4`.

Examples:

```sh
cargo build --release -p noctum-micro --features diagnostics
cargo build --release -p noctum-micro --no-default-features \
  --features fast-math,wide-4,voice-block-4,downsampling,filter-ota-lite,engine-analog-rev2,reverb-fdn8,diagnostics
```

### Choosing the reverb

A program's Reverb effect runs the reverb the build's features name:
`reverb-fdn4`, `reverb-fdn8`, `reverb-fdn16`, `reverb-plate`, `reverb-hall`,
`reverb-spring` or `reverb-convolution`, at most one, and the Schroeder with
none. Each model's `FEATURES_*` set in `hardware/daisy/Makefile` names its own:
FDN 8, or FDN 4 on Micro 6. To compare them on Micro 4:

```sh
cd hardware/daisy
make run-micro-4-schroeder
make run-micro-4-fdn4
make run-micro-4
```

Only one is linked in, as all of them together overflow the image window. The
costs are in [`EFFECTS_REVIEW.md`](../../../EFFECTS_REVIEW.md#reverb-algorithms).

`reverb-convolution` is for listening only: its tail is cut to 0.3 s by the
effect memory, it takes about 40 % of the block on Micro 4 on top of the voices,
so busy programs glitch, and it does not run in real time on Micro 1.

## Flashing

### Via Daisy bootloader (DFU)

Put the Daisy in bootloader mode (press BOOT + RESET, release RESET, release
BOOT) and upload:

```sh
dfu-util -a 0 -s 0x90040000:leave \
  -D noctum-micro.bin -d ,0483:df11
```

### Via probe-rs

With a debug probe attached:

```sh
cd hardware/daisy
cargo run --release -p noctum-micro
```

The `.cargo/config.toml` sets the runner to `probe-rs run --chip STM32H750IB`.

## Diagnostics

Build with the `diagnostics` feature to enable RTT logging:

```sh
DEFMT_LOG=debug cargo run --release -p noctum-micro \
  --features diagnostics
```

The firmware logs parameter changes (`PARAM:`), queue overflows, and overrun
events. `PERF` warnings appear when the audio task reaches 85% of the
320,000-cycle deadline in any 1,500-block window.

Production builds omit diagnostics.

## Profiling

The `audio-profiling` feature measures Cortex-M7 DWT cycle counts per DSP stage
(envelopes/modulation, oscillators, filter, amplifier/pan, effects, master
output). The oscillator total is further split into control updates, waveform
generation, and sub/noise/mix cycles.

```sh
cargo run --release -p noctum-micro --features audio-profiling
```

### Standalone DSP benchmark

Runs a fixed set of test cases without SAI, DMA, USB, or executor overhead.
The default build compiles stage profiling out; use it for performance comparisons:

```sh
NOCTUM_BENCH_CONTROL_DIVISOR=2 cargo run --release -p noctum-micro --bin bench-dsp
```

Add `--features audio-profiling` for a separate diagnostic build that also reports
stage timings. Even its `raw_*` measurements come from a profiling-enabled binary.
The startup banner identifies the build, timing configuration, and control divisor.

See the [performance measurement guide](../../../hardware/daisy/firmware/PERFORMANCE.md)
for exact timing boundaries, counter storage, stage hooks, and comparison rules.

### Factory-preset benchmark

Evaluates all 512 Layer A programs from the Prophet Rev2 v1.0 factory bank.
Each program receives a four-note chord (C3, E3, G3, C4; MIDI 60, 64, 67, 72) at full velocity and
measures block time across attack, steady-state, and parameter-change scenarios.

The bank must already live in QSPI at offset `0x006DA000` (end of the 8 MiB
flash, clear of MIDI program storage). Flash it once via probe-rs (ST-Link),
then run the benchmark:

```sh
cd hardware/daisy
make factory-banks-flash
make bench-factory-banks-micro-4
```

Pass Through voice-budget sweeps (same corpus and effects; filter forced to
Pass Through) at 1, 2, and 4 compile-time voices:

```sh
make bench-factory-banks-pass-1
make bench-factory-banks-pass-2
make bench-factory-banks-pass-4
```

`make factory-banks-flash` compresses the Rev2 factory `.syx` via
`tools-host` (`factory-banks-compress`) into `target/factory-bank.zlib`, then
runs the on-target `factory-banks-flash` binary from `tools-micro`. That image
decompresses into SDRAM, programs the end-of-flash QSPI region, and verifies
the expected CRC32. It does not erase MIDI program catalogs or slots.

The benchmark reports average, p95, p99, maximum cycles, headroom, and
over-budget block counts per program.

## Audio reliability

SAI receive overruns and transmit underruns are recoverable. Both DMA rings
resynchronize automatically, and the firmware fades to silence before resuming.
MIDI control processing is bounded per audio block so a burst cannot
indefinitely delay DMA servicing.

The user LED shows overruns as three full-brightness flashes (25 ms on/off).

## USB audio capture

When a host opens the USB audio capture interface, post-effects stereo output
is mirrored as packed 24-bit PCM at 48 kHz. SAI remains the synth clock and
never waits for USB. A lock-free frame ring bridges 32-frame render blocks to
1 ms USB packets with 47–49 frames per packet to absorb clock drift.

## USB MIDI identity

Firmware uses temporary VID/PID `0xC0DE:0xCAFE` for local development. Before
public release:
1. Request a project PID under pid.codes community VID `0x1209`.
2. Update `DEVELOPMENT_VID` and `DEVELOPMENT_PID` in the USB MIDI component.
3. Verify the release identity on every supported host OS.

## Program storage

8 banks × 128 complete two-layer programs are stored as 3072-byte records in
4 KiB QSPI blocks. Index A is at `0x000C0000`, Index B at `0x000C1000`, and
1025 patch blocks occupy `0x000C2000..0x004C3000` (exclusive end). Exactly 1024
blocks are live and one is the copy-on-write spare. The
bootloader/application reservation below this region and the high-address raw
factory bank are never erased.

Each block has a logical slot, wrapping generation, payload CRC, header CRC, and
commit byte programmed last. A save writes and verifies the spare, commits the
block, appends and commits one index-journal pointer, then erases the old block
to become the next spare. An ordinary save performs two 4 KiB erases and 16
page/commit program operations. Repeated saves of one slot alternate between two
blocks; saves spread across slots naturally rotate the spare through their old
blocks.

The two index snapshots are recoverable caches. Boot chooses the newest valid
snapshot and ignores torn journal entries. If one index is lost, the other is
used. If both are lost, firmware scans committed block headers, selects the
newest valid generation per logical slot, restores default blocks for missing
slots, and rebuilds an index. Old pre-indexed storage is intentionally not
migrated: the region is reformatted and programs must be reimported.

One thread-mode task owns QSPI; neither flash erase nor page programming runs in
the audio path. Diagnostics distinguish invalid records, corrupt stores,
verification failure, and flash failure, and report sequencer record status,
step changes, and six-note overflow.

Bank Select (CC0/CC32, values 0–7) followed by Program Change loads a program.
Rev2 and Prophet '08 Program Data SysEx messages save to their addressed slot.

## Tests

The Daisy workspace defaults to the Cortex-M target. Supply the host target for
unit tests:

```sh
cargo test -p noctum-micro --lib --target aarch64-apple-darwin
```

Board-level tests for `embassy-daisy`:

```sh
cargo test -p embassy-daisy --features seed_1_1
```
