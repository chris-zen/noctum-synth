# noctum

Userspace Noctum Mini frontend: `synth-prophet` (on `synth-core`) over ALSA (USB UAC2 gadget playback +
raw MIDI).

Built into Buildroot images via `external/package/noctum`. Cross-compilation uses
Docker rustup 1.93 (see `hardware/rpi/Dockerfile`), not Buildroot’s older
`rust-bin`.

## Host check (Linux container)

```bash
cd hardware/rpi
./scripts/docker-run.sh sh -c 'cargo build --release --manifest-path firmware/Cargo.toml --target aarch64-unknown-linux-gnu'
```

## Runtime env

| Variable | Default | Meaning |
| --- | --- | --- |
| `NOCTUM_AUDIO_OUTPUT` | Image-specific | Initial output on images with both routes. Use `/etc/init.d/S99noctum audio usb` or `/etc/init.d/S99noctum audio onboard` to switch at runtime |
| `NOCTUM_AUDIO_DEVICE` | Image-specific PCM or ALSA auto-detection | ALSA PCM used by the `onboard` output (S24_3LE / S32 / S16) |
| `NOCTUM_MIDI_DEVICE` | the port chosen on the panel, else the first `/dev/snd/midi*` | Raw MIDI device path; a fixed path ignores the panel's MIDI input choice |
| `NOCTUM_SETTINGS` | `/data/config/noctum-settings` | File that keeps the audio output, MIDI port, MIDI channel and Noctum Remote choices made on the panel; it wins over `NOCTUM_AUDIO_OUTPUT` |
| `NOCTUM_PROGRAMS` | `/data/programs` | Directory of the stored programs, one file per bank and program (`src/programs.rs`) |
| `NOCTUM_PANEL_SNAPSHOT` | unset | A file that keeps a picture (PPM) of what the screen shows, written at most twice a second: for looking at a board with nobody at its screen |
| `NOCTUM_PERIOD_FRAMES` | `512` (~10.7 ms @ 48 kHz) | ALSA period size |
| `NOCTUM_BUFFER_PERIODS` | `3` (~32 ms buffer) | Periods in the ALSA buffer |

## Build features

| Cargo feature | Used for | `synth-prophet` flags / voices |
| --- | --- | --- |
| `perf-zero2` (default) | Pi Zero 2 W | `wide-1`, `filter-ota-lite`, `profiling`, `fast-math`; 16 voices / 2 layers |
| `perf-rpi3` | Pi 3 | as `perf-zero2` with `filter-ota-cascade`, the full Analog OTA Cascade |
| `perf-opizero2w` | Orange Pi Zero 2W | `wide-4`, `filter-ota-lite`, `profiling`; 16 voices / 2 layers |
| `perf-rpi4` | Pi 4 | desktop defaults: `wide-4`, `filter-all`, `serde`, plus `profiling`; 16 voices / 2 layers |

Buildroot takes the feature set from `BR2_PACKAGE_NOCTUM_FEATURES`, which defaults by CPU (`cortex-a72` → `perf-rpi4`, otherwise `perf-zero2`); the Pi 3 configs set `perf-rpi3` and the Orange Pi configs `perf-opizero2w`.

## Fast iteration

1. Edit firmware / `synth-core` / `synth-prophet`.
2. One-time: `make -C hardware/rpi sdk-extract PLATFORM=zero2-dev`
3. `make -C hardware/rpi deploy PLATFORM=zero2-dev HOST=192.168.42.1`
4. Service restarts; no full image rebuild.

## Front panel

On the Orange Pi image `noctum` also runs the front panel: `src/panel/` samples
five encoders and sends the Prophet Rev2 UI of `synth-prophet-rev2-panel` to the
ILI9341 screen, in two threads. The audio loop (`report_to_panel` in
`src/main.rs`) writes the shared `UiStatus` and `PatchMirror`; the screen thread
turns the panel's requests into `AudioCommand`s. The device code (`src/devices/`:
GPIO character device, spidev) and the screen (`src/screen/`: ILI9341, canvas)
are in the library, so the test binaries share them. Settings and wiring are in
[`hardware/orange-pi/README.md`](../../orange-pi/README.md#front-panel).

The **Settings** view (audio output, MIDI input and channel, network, power) is
the Mini's own: `src/settings/` describes the pages as data
(`pages.rs`), keeps the choices (`store.rs`), follows the MIDI ports
(`midi.rs`, read by the MIDI thread in `src/midi.rs`) and carries out what the
pages ask (`mini.rs`). The panel crate draws them when built with its `settings`
feature, which the Micro leaves off. What the pages do is in the
[Orange Pi README](../../orange-pi/README.md#settings).

**Noctum Remote** (`src/remote.rs`) lets a MIDI controller stand in for the
encoders with control changes 40 to 51, on every channel or on the one chosen. `src/midi.rs`
hands them to the panel's input channel; with a port of its own the remote has a
thread of its own. The protocol is in the
[Orange Pi README](../../orange-pi/README.md#noctum-remote-midi-controls).

Two binaries check the hardware without the synth:

- `display-test` (`src/bin/display-test/`) drives the screen: a test card, colours
  and a sweep, with the frame rate. Usage and what to expect are in the
  [screen section](../../orange-pi/README.md#front-panel-screen).
- `encoder-test` (`src/bin/encoder-test/`) prints the encoder lines at rest and
  every turn and press.

The unit tests (`cargo test`) need `libasound` installed, because the package
builds the ALSA binary too. The panel threads are tested against a recording
bus, with no hardware.

## On-device DSP benches

Offline (no ALSA) timing of the engine against the ALSA period budget
(`NOCTUM_PERIOD_FRAMES`, default 512 → ~10.67 ms). Uses the same
`RenderProfiler` instrumentation as Daisy; RPi measures wall-clock nanoseconds.

From the host (streams output live over SSH):

```bash
make -C hardware/rpi bench-dsp PLATFORM=zero2-dev HOST=192.168.42.1
make -C hardware/rpi bench-factory PLATFORM=zero2-dev HOST=192.168.42.1 \
  SYSEX=/path/to/Rev2_Programs_v1.0.syx
```

`SKIP_BUILD=1` reuses the last cross-build. `RESTART=0` leaves `S99noctum` stopped.
Logs also land on the board under `/data/logs/bench-dsp.txt` and
`bench-factory.txt`. Factory SysEx is the packed 512-program corpus expected by
`factory_corpus_acceptance` (exactly `512 * PROGRAM_DATA_SYSEX_LEN` bytes).

Block counts scale with `NOCTUM_PERIOD_FRAMES` so a 512-frame period runs far
fewer iterations than Daisy’s 32-frame blocks (same rendered-sample budget).
Override with `NOCTUM_BENCH_WARMUP_BLOCKS`, `NOCTUM_BENCH_MEASURED_BLOCKS`,
`NOCTUM_BENCH_PROFILED_BLOCKS`.
