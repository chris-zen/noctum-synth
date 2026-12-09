# synth-rpi

Userspace Noctum Mini frontend: `synth-prophet` (on `synth-core`) over ALSA (USB UAC2 gadget playback +
raw MIDI).

Built into Buildroot images via `external/package/synth`. Cross-compilation uses
Docker rustup 1.93 (see `hardware/rpi/Dockerfile`), not Buildroot’s older
`rust-bin`.

## Host check (Linux container)

```bash
cd hardware/rpi
./scripts/docker-run.sh sh -c 'cargo build --release --manifest-path firmware/Cargo.toml --target arm-unknown-linux-gnueabihf'
```

## Runtime env

| Variable | Default | Meaning |
| --- | --- | --- |
| `SYNTH_AUDIO_DEVICE` | `hw:UAC2Gadget,0` | ALSA PCM playback (S24_3LE) |
| `SYNTH_MIDI_DEVICE` | first `/dev/snd/midi*` | Raw MIDI device path |
| `SYNTH_PERIOD_FRAMES` | `512` (~10.7 ms @ 48 kHz) | ALSA period size |
| `SYNTH_BUFFER_PERIODS` | `3` (~32 ms buffer) | Periods in the ALSA buffer |

## Build features

| Cargo feature | Used for | `synth-prophet` flags / voices |
| --- | --- | --- |
| `perf-zero2` (default) | Pi Zero 2 W | same as `perf-zero`; 16 voices / 2 layers |
| `perf-rpi3` | Pi 3 | as `perf-zero2` with `filter-ota-cascade`, the full Analog OTA Cascade |
| `perf-rpi4` | Pi 4 | desktop defaults: `wide-4`, `filter-all`, `serde`, plus `profiling`; 16 voices / 2 layers |
| `perf-zero` | Pi Zero W (legacy) | `wide-1`, `filter-ota-lite`, `profiling`, `fast-math`; 1 voice / 1 layer |

Buildroot takes the feature set from `BR2_PACKAGE_SYNTH_FEATURES`, which defaults by CPU (`cortex-a72` → `perf-rpi4`, other `aarch64` → `perf-zero2`, else `perf-zero`); the Pi 3 configs set `perf-rpi3`.

## Fast iteration

1. Edit firmware / `synth-core` / `synth-prophet`.
2. One-time: `make -C hardware/rpi sdk-extract PLATFORM=zero2-dev`
3. `make -C hardware/rpi deploy PLATFORM=zero2-dev HOST=192.168.42.1`
4. Service restarts; no full image rebuild.

## On-device DSP benches

Offline (no ALSA) timing of the engine against the ALSA period budget
(`SYNTH_PERIOD_FRAMES`, default 512 → ~10.67 ms). Uses the same
`RenderProfiler` instrumentation as Daisy; RPi measures wall-clock nanoseconds.

From the host (streams output live over SSH):

```bash
make -C hardware/rpi bench-dsp PLATFORM=zero2-dev HOST=192.168.42.1
make -C hardware/rpi bench-factory PLATFORM=zero2-dev HOST=192.168.42.1 \
  SYSEX=/path/to/Rev2_Programs_v1.0.syx
```

`SKIP_BUILD=1` reuses the last cross-build. `RESTART=0` leaves `S99synth` stopped.
Logs also land on the board under `/data/logs/bench-dsp.txt` and
`bench-factory.txt`. Factory SysEx is the packed 512-program corpus expected by
`factory_corpus_acceptance` (exactly `512 * PROGRAM_DATA_SYSEX_LEN` bytes).

Block counts scale with `SYNTH_PERIOD_FRAMES` so a 512-frame period runs far
fewer iterations than Daisy’s 32-frame blocks (same rendered-sample budget).
Override with `SYNTH_BENCH_WARMUP_BLOCKS`, `SYNTH_BENCH_MEASURED_BLOCKS`,
`SYNTH_BENCH_PROFILED_BLOCKS`.
