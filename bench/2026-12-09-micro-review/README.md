# Micro review benchmarks, 2026-12-09

These are the measurements behind
[hardware/daisy/firmware/REVIEW-2026-12.md](../../hardware/daisy/firmware/REVIEW-2026-12.md).
Every run was on one Daisy Seed (STM32H750, 480 MHz) over an ST-Link V3.
Live runs used USB MIDI and USB audio from a Mac.

## Layout

| Path | Contents |
|---|---|
| `baseline/` | `main` plus the boot fix, production `bench-dsp`, divisors 1/2/4, both models, 3 runs (`summary.md`), and a live run |
| `bootfix-only/` | Live run with only the boot fix, before the queue fix |
| `candidate-queue/` | Ordered performance queue (a0da3adb) |
| `candidate-stack/` | Boot stack fix ELFs |
| `candidate-backpressure/` | USB back-pressure (a37119d9), live plus the patch flood |
| `candidate-budget/` | Recovering control budget; `vs-baseline.md` compares it with the baseline |
| `candidate-fade/` | Live patch fade (569f1350), patch flood |
| `candidate-divisor/` | `CONTROL_DIVISOR = 2`, live runs on both models |
| `noflip/` | Factory bench without flip-link, for finding 12 |
| `factory-fix/` | Factory bench after the stack fix: Micro 4 d2/d4/d8, Micro 1 d2, with program-change timing |
| `sweep/` | bench-dsp, Micro 4 d2–d16 and the 48 kHz `micro-3-probe` d1–d16, plus its d8 stage profile |
| `candidate-divisor8/` | Micro 4 at d8, live stress run |
| `divisor-null-ota-lite-d16-d32.txt` | Host null test at d16 and d32 |
| `divisor-null-ota-lite.txt` | Host null test across 512 factory programs, d2/d4/d8 against d1 |

The measured ELFs (176 MB) are not committed. `elf-sha256.txt` records each one,
so a rebuild from the commit it names can be checked against it.
Each `*.log.stress` file is the `micro-stress` output that goes with its
`*.log`.

## Scripts

| Script | Use |
|---|---|
| `build-bench.sh` | Builds a bench ELF into its own target directory (`BIN=bench-dsp`, divisor argument) |
| `build-firmware.sh` | Builds a dev firmware image |
| `run-factory-queue.sh` | Runs the stage profile and the factory benches back to back |
| `run-elf.py`, `run-matrix.sh`, `run-paired.sh` | Run ELFs on the board, alternating baseline and candidate |
| `summarize.py` | Medians, max and overruns into markdown tables |
| `live-run.py` | Flashes the firmware, runs `micro-stress` scenarios, captures RTT |
| `live-summary.py` | Block-cycle and xrun summary of a live log |
| `boot-log.py` | Captures boot RTT, including the stack peak |

To rerun the stress scenarios from the repository root:

```sh
cargo run --release -p synth-capture --bin micro-stress -- release-flood
cargo run --release -p synth-capture --bin micro-stress -- patch-flood --syx <factory.syx>
```

`patch-flood` sends edit-buffer SysEx, so it never writes stored programs.
