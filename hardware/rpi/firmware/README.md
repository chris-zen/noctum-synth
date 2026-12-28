# noctum

Userspace Noctum Mini frontend: `synth-prophet` or `synth-chimera` (on `synth-core`) over ALSA
(USB UAC2 gadget playback + raw MIDI). The player chooses the instrument on the panel.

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
| `NOCTUM_SETTINGS` | `/data/config/noctum-settings` | File that keeps the instrument, audio output, MIDI port, MIDI channel and Noctum Remote and filter oversampling choices made on the panel; it wins over `NOCTUM_AUDIO_OUTPUT` |
| `NOCTUM_PROGRAMS` | `/data/programs` | Directory of the stored programs, one file per bank and program (`src/programs.rs`); Chimera's are in its `chimera/` (`src/chimera/programs.rs`) |
| `NOCTUM_PANEL_SNAPSHOT` | unset | A file that keeps a picture (PPM) of what the screen shows, written at most twice a second: for looking at a board with nobody at its screen |
| `NOCTUM_AUDIO_CPU` | `1` | Core the audio thread is pinned to (`off` leaves it free). It also gets `SCHED_FIFO` 80 and `mlockall`; a refusal is logged once and the synth plays on |
| `NOCTUM_IO_CPU` | `0` | Core of every other thread (screen, encoders, MIDI, Noctum Remote, program files); `off` leaves them free. A core the host does not have is skipped |
| `NOCTUM_AUDIO_THREADS` | `3` with `perf-opizero2w`, else `1` | Threads that render (`src/audio_threads.rs`). The audio thread is one; workers take the cores that are neither its own nor the I/O core, then the I/O core |
| `NOCTUM_FILTER_OVERSAMPLING` | unset | `off`, `x2` or `x4`; wins over the Settings page, whose default is Off |
| `NOCTUM_PERIOD_FRAMES` | `512` (~10.7 ms @ 48 kHz) | ALSA period size |
| `NOCTUM_BUFFER_PERIODS` | `3` (~32 ms buffer) | Periods in the ALSA buffer |

## Audio threads

The engines render a period in phases, and
[`synth-parallel`](../../../synth-parallel) spreads their work over
`NOCTUM_AUDIO_THREADS` threads: the Rev2's voice blocks and layer effects
([Phased Rendering](../../../docs/src/sdk/phased-rendering.md)), Chimera's
voices. One pool serves both instruments. The audio thread
is the conductor: it applies the control messages, renders its share and writes
to ALSA. The workers run at its priority, each on a core of its own. Only the
Orange Pi Zero 2W build defaults to more than one thread; measured times per
thread count and oversampling setting are in the
[Orange Pi README](../../orange-pi/README.md#audio-threads).

## Instruments

`src/instrument.rs` names them and holds the choice. Both engines are built at
start and live for the whole run, so a change allocates nothing: the audio
thread fades out, the one left lets go (`src/rack.rs`), and the other fades in.
The Rev2 cannot cut what sounds, so after it is left it renders unheard until
silent, for 20 s at the most. MIDI and the panel (`src/panel/any.rs`, an enum
over the instruments' panels) follow the choice. Chimera's own parts are in
`src/chimera/`. What the player sees is in the
[Orange Pi README](../../orange-pi/README.md#instruments).

## Build features

| Cargo feature | Used for | `synth-prophet` flags / voices |
| --- | --- | --- |
| `perf-zero2` (default) | Pi Zero 2 W | `wide-1`, `filter-ota-lite`, `profiling`, `fast-math`; 16 voices / 2 layers |
| `perf-rpi3` | Pi 3 | as `perf-zero2` with `filter-ota-cascade`, the full Analog OTA Cascade |
| `perf-opizero2w` | Orange Pi Zero 2W | `wide-4`, `voice-block-4`, `render-phases`, `filter-ota-cascade`, `filter-oversampling`, `profiling`; 16 voices / 2 layers |
| `perf-rpi4` | Pi 4 | desktop defaults: `wide-4`, `filter-all`, `serde`, plus `profiling`; 16 voices / 2 layers |

Buildroot takes the feature set from `BR2_PACKAGE_NOCTUM_FEATURES`, which defaults by CPU (`cortex-a72` → `perf-rpi4`, otherwise `perf-zero2`); the Pi 3 configs set `perf-rpi3` and the Orange Pi configs `perf-opizero2w`.

## Fast iteration

1. Edit firmware / `synth-core` / `synth-prophet`.
2. One-time: `make -C hardware/rpi sdk-extract PLATFORM=zero2-dev`
3. `make -C hardware/rpi deploy PLATFORM=zero2-dev HOST=192.168.42.1`
4. Service restarts; no full image rebuild.

## Front panel

On the Orange Pi image `noctum` also runs the front panel: `src/panel/` samples
five encoders and sends the UI of the instrument's panel crate
(`synth-prophet-rev2-panel` or `synth-chimera-panel`, built on `synth-panel`)
to the ILI9341 screen, in two threads. The audio loop
(`report_to_panel` in `src/main.rs`) writes the shared `UiStatus` and `PatchMirror`; the screen thread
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

The unit tests (`RUST_MIN_STACK=16777216 cargo test`) need `libasound` installed,
because the package builds the ALSA binary too. The panel threads are tested against a recording
bus, with no hardware.

## On-device DSP benches

### Worst-case patch and option sweep

`bench-torture` times the worst-case patch (`synth_prophet::rev2::stress`, see
[`plans/noctum-mini-multicore/plan.md`](../../../plans/noctum-mini-multicore/plan.md) §5) and ranks
the engine's options by cost:

```bash
make -C hardware/rpi bench-torture PLATFORM=zero2-dev HOST=192.168.42.1 TORTURE_ARGS=all
```

`TORTURE_ARGS` is `torture`, `sweep`, `voices` or `all` (default). `torture` runs every layer mode (Stack,
Normal, Split) at oversampling Off, x2 and x4, every compiled filter model, the arpeggiator variant
and one `Auto` case that must match x4 at 48 kHz. `sweep` runs each option alone against a plain
baseline and prints a ranking, costliest first: use it to update `FILTER_COST_RANK` and
`REVERB_COST_RANK` in the stress module. `voices` holds one to sixteen notes of a plain patch, to show
what each further voice block costs. Logs land in `/data/logs/bench-torture.txt`.

| Variable | Default | Meaning |
| --- | --- | --- |
| `NOCTUM_BENCH_TORTURE_BLOCKS` | `600` | Measured blocks per case (enough for one patch re-application) |
| `NOCTUM_BENCH_TORTURE_PROFILED_BLOCKS` | `200` | Blocks of the stage-profile pass |
| `NOCTUM_BENCH_SLICE_FRAMES` | `32` | Longest slice of a voice block or a layer's effects that a thread takes at once |
| `NOCTUM_BENCH_OVERSAMPLING` | `off` | `bench-factory-banks`: `off`, `x2`, `x4` or `auto`. The Mini's default is Off |
| `NOCTUM_FACTORY_NOTES` | `4` | `bench-factory-banks`: `16` holds one note per voice |

`bench-factory-banks` ends with `TORTURE_CHECK` lines: the heaviest factory program (by median period,
so that one period the scheduler delays does not choose it) and the worst-case patch, stage by stage. `covered=false` or `result=MISSING` means a factory program costs more than the
worst case in some stage, so the patch misses something. Run the corpus once per oversampling value and
once with `NOCTUM_FACTORY_NOTES=16` to get the full table.

### Threads

`bench-torture`, `bench-dsp` and `bench-factory-banks` take `--threads N` (else
`NOCTUM_AUDIO_THREADS`) and set the calling thread up as the audio thread. They
pause `NOCTUM_BENCH_GAP_US` (default 1000, not timed) after each block, so the
workers sleep and wake as they do between periods. Each case prints a `threads`
line per thread: busy and waiting time per block. Stage profiles are of a
render on one thread, so they are the work of the engine, not the time of a
period.

`bench-chimera` takes `--threads N` too. It plays every factory patch of Chimera
with all voices sounding and prints the mean and worst time of a period, and a
check sum of the output that no number of threads changes.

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
