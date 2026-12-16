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
| `NOCTUM_MIDI_DEVICE` | first `/dev/snd/midi*` | Raw MIDI device path |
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
