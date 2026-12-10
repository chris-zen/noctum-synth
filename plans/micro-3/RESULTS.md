# Micro 3: results

Branch `claude/micro-3-287ec9`, 2026-12-10. Board: Daisy Seed (STM32H750, 480 MHz). The budget
is 320,000 cycles per 32-frame block at a 48 kHz output.

## Recommendation

**Micro 3 = 3 scalar voices at 32 kHz DSP, 3:2 upsampled to 48 kHz, fast oscillator, OTA
Lite, control divisor 12 (2.67 kHz control rate).** This is the `micro-3` Makefile model.

- The worst factory block is **71.1 % / 71.3 %** (two runs), 3.7 points under the 75 % line.
- Bandwidth: flat to 13.5 kHz, −3 dB at 15.0 kHz.
- Control-rate null against d1: median −27.7 dB.

How the rule picks it (worst factory block ≤ 75 %, then the highest DSP rate, then the
highest control rate):

1. **48 kHz does not fit at any divisor.** On the fast oscillator the worst block is 86 % even
   at d32 and d64, and the analog oscillator is costlier still.
2. **32 kHz fits from d12 up**, on the fast oscillator only:
   - d8: 78.7 %, d10: 77.1 %, d12: 71.1 %.
   - From d12 up the worst case is the same note attack (program 4-117) at about 71 %. A
     higher divisor buys no headroom there.

**Stack headroom: 41 %.** The firmware now builds the engine in place in its static. Before
that, the fast oscillator took the boot stack peak to 55.9 of 64.4 KB (13 % headroom, below the
25 % rule); now it is 37.8 KB on either oscillator (see [Stack](#stack)).

## What there is

- **Voices.** `voice-packs-3` (firmware feature) sets `model::VOICE_PACKS = 3`, the engine's
  `PACKS`. With `wide-1` and `voice-block-1` each block is one scalar voice, so that gives
  three voices. Before this, the firmware and `bench-dsp` hard-coded one block, and only the
  factory bench knew `voice-packs-2`.
- **Rate.** `downsampling-3-2` renders at 32 kHz and reconstructs 48 kHz with the shared
  `RationalUpsampler<3, 2>` (`synth-core/src/dsp/rational_upsampler.rs`, from the micro-4-32k
  session).
  - This branch's first upsampler (`Upsampler3To2`, kept on branch `micro-3-own-resampler`)
    set the band edges.
  - Its design script, [scripts/design_3_2.py](scripts/design_3_2.py), stays here.
- **In-place construction.** `SynthEngineWithMemory::init_in_place` builds the engine in a
  `MaybeUninit` slot. The firmware's `bring_up_engine` uses it on `ENGINE.try_uninit()`.
  - The engine, its voice pool (block by block) and each layer are written in place, so no
    engine-sized or pool-sized temporary exists.
  - `new` and `new_with_effects_memory` use the same field writer, so all three build the same
    engine. A host test checks in-place against by-value, bit for bit.
  - These are synth-prophet's first `unsafe` blocks: `write_fields` and
    `VoicePool::write_new`. A destructuring guard stops compiling when a field is added.
- **Control divisor.** `model::CONTROL_DIVISOR` is 12 for `downsampling-3-2` with
  `voice-packs-3`.
- **Makefile models:**

| Model | DSP rate | Oscillator | Use |
|---|--:|---|---|
| `micro-3` | 32 kHz | fast | The model |
| `micro-3-48k` | 48 kHz | fast | Comparison |
| `micro-3-analog` | 32 kHz | analog Rev2 | Comparison |
| `micro-3-48k-analog` | 48 kHz | analog Rev2 | Comparison |

## The 3:2 resampler

The micro-4-32k session wrote the shared implementation; its full write-up is in
`bench/2026-12-09-micro-4-32k/RESULTS.md` on that branch.

- Structure: a 72-tap Parks-McClellan prototype at 96 kHz, split into 3 branches of 24 taps:
  48 MAC per stereo output frame.
- Passband: ±0.02 dB to 13.5 kHz, −3 dB at 15.0 kHz, −9 dB at 16 kHz.
- Images: at least 80 dB down.
- Latency: 0.37 ms (35.5 samples at 96 kHz).
- **Cost on the board:** 226 cycles per output frame, 7,246 per block, **2.2 % of the
  budget** (`bench-dsp` `rate-adapter` case, `fast32/logs`). micro-4-32k measured 40 cycles
  per frame for the 2:1 half-band. The 48 kHz passthrough costs 9.
- Compared with Micro 4's 2:1 path (24 kHz DSP, −3 dB at 10.6 kHz, images 27 dB down at
  8 kHz), the 3:2 path gives 4.4 kHz more bandwidth and clean images.

## Measurements

All `bench-dsp` numbers are production builds, one run each, as % of the budget.

### bench-dsp: U1-001, notes held (3 voices sound), average / max

| Divisor | 48 kHz analog | 48 kHz fast | 32 kHz analog | 32 kHz fast |
|--:|--:|--:|--:|--:|
| 1 | 187 / 188 | 192 / 193 | 129 / 133 | 129 / 134 |
| 2 | 126 / 127 | 119 / 120 | 89 / 92 | 81 / 84 |
| 4 | 95 / 96 | 81 / 81 | 68 / 70 | 56 / 59 |
| 8 | 79 / 80 | 61 / 62 | 58 / 61 | 43 / 46 |
| 16 | 71 / 72 | 52 / 52 | 52 / 55 | 37 / 40 |
| 32 | 67 / 68 | 47 / 48 | 49 / 52 | 34 / 37 |
| 64 | 65 / 68 | 44 / 48 | 48 / 51 | 32 / 36 |

- The full per-case tables are produced by `table.py <dir> <prefix>`. The worst
  `bench-dsp` case is `control-burst-params-8`: 32 kHz fast is 71 / 58 / 51 % at d4 / d8 /
  d16.
- The 32 kHz analog sweep used this branch's first upsampler, which has the same tap count
  and cost.
- Three scalar voices cost less than the earlier 4-lane 48 kHz probe (`micro-3-probe`):
  - 79 % vs 91 % at d8 (analog);
  - 61 % vs 69 % at d8 (fast).

### Factory bench: worst block over all 512 programs and every scenario (profiling build)

| Config | d2 | d4 | d8 | d10 | d12 | d16 | d32 | d64 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 48 kHz fast | | | 100.2 | | | 89.1 | 86.2 | 86.5 |
| **32 kHz fast** | 124.3 | 94.9 | 78.7 | 77.1 | **71.1 / 71.3** | 71.3 / 71.2 | 64.5 | 68.8 |

- **Worst programs** (bank-program):
  - At 32 kHz: 4-117 in its `layer-a-attack` scenario at d10 and above; 4-117 in its
    `layer-a-controls` scenario at d8.
  - At 48 kHz d32 and d64: 1-97, steady.
- **Run-to-run variation** is about 0.2 points (d12 and d16 each ran twice).
- **d64 is slightly worse than d32 at both rates.** The worst case moves to a steady
  (sequenced) program, as it did on Micro 4.
- **Analog oscillator:** the factory bench was not run at 32 kHz. `bench-dsp` puts analog
  15 points above fast at d16, so it would not fit, and micro-4-32k measured 88 % for the
  4-lane equivalent.
- **Program change** (`FACTORY apply`, 512 programs, four notes held): median 94k cycles, max
  102k (32 %), the same in every build. It runs in one block on top of the render, as on
  Micro 4 and Micro 1 (review finding 10).
- Summaries come from `factory-summary.py factory/logs/*.log`.

### Sound: host control-divisor null at 32 kHz DSP

`control_divisor_null`, 512 factory programs, OTA Lite: the residual of divisor n against d1
at the same rate. The d8 and d16 rows are from micro-4-32k; d2, d4 and d12 are from this
branch (`null/`).

| Divisor | Control rate | Median | p90 | Worst |
|--:|--:|--:|--:|--:|
| 2 | 16 kHz | −47.6 dB | −21.8 dB | +3.3 dB (Rip It Down) |
| 4 | 8 kHz | −39.2 dB | −13.8 dB | +4.4 dB (Atonal Bells) |
| 8 | 4 kHz | −32.8 dB | −7.8 dB | +5.4 dB |
| **12** | **2.67 kHz** | **−27.7 dB** | **−6.4 dB** | +4.7 dB (Feedback Machine) |
| 16 | 2 kHz | −26.1 dB | −3.9 dB | +5.4 dB |

- d12 at 32 kHz (2.67 kHz control) sits close to Micro 4 today: 24 kHz, d8, 3 kHz control,
  −29.9 dB median.
- In the review, nobody heard a loss at Micro 4's d8.
- The residual is a waveform difference, not a listening test. Audition the worst programs
  before shipping.

### Stack

Boot, `diagnostics` firmware, peak over the boot log, in bytes:

| Firmware | Engine built | Peak | Stack | Use | Headroom |
|---|---|--:|--:|--:|--:|
| 48 kHz, analog, own upsampler | by value | 44,332 | 65,024 | 68 % | 32 % |
| 32 kHz, analog, shared upsampler | by value | 45,548 | 64,640 | 70 % | 30 % |
| 32 kHz, fast | by value | 55,852 | 64,448 | 87 % | 13 % |
| 32 kHz, fast | engine in place, pool by value | 47,788 | 64,448 | 74 % | 26 % |
| **32 kHz, fast (`micro-3`)** | **engine and pool in place** | **37,804** | **64,448** | **59 %** | **41 %** |
| 32 kHz, analog (`micro-3-analog`) | engine and pool in place | 37,868 | 64,640 | 59 % | 41 % |

**Why the fast engine was bigger.** Its engine static grows only 192 bytes over the analog one.
The osc-opt session traced the rest from the ELF's prologue frame sizes (`frames.py`):
- `bring_up_engine`'s frame was 35.4 KB with the analog engine and 45.9 KB with the fast one.
- LLVM kept more of the inlined `new_with_effects_memory` / `apply_patch` temporaries alive
  at once.

**After building in place:**

| Frame | Size |
|---|--:|
| `bring_up_engine` (the program's `Patch` and the inlined `apply_patch`) | 20.3 KB |
| `write_layer` | 7.6 KB |
| `write_default_patch` | 4.2 KB |
| `VoicePool::write_block` | 3.9 KB |
| `write_voice_pool` | 3.6 KB |

`write_voice_pool` was 17.6 KB while the pool was still built by value.

**Render cost is unchanged:** `bench-dsp` d12 gives U1-001 125.5k (39 %), between d8 (138k)
and d16 (118k) (`inplace/logs`).

## Follow-ups

1. **Other models.** The in-place bring-up applies to every model, but the stack peak was
   measured on Micro 3 only.
   - The benches (`bench-dsp`, `bench-factory-banks`) still build engines by value on their
     own stacks.
2. **Live stress run** of `micro-3` (`micro-stress` scenarios, as in the review). Only the
   benches ran here.
3. **Listening:** d12 at 32 kHz against Micro 4 today, on the worst null programs (Feedback
   Machine, RillyTrilly, Level Up!).
4. **Program change** at 32 % in one block, unchanged; see review finding 10.

## Layout and reproduction

Bench archive: `bench/2026-12-09-micro-3/`. ELFs are not committed; `elf-sha256.txt` records
each one.

| Path | Contents | Model as built (old label) |
|---|---|---|
| `sweep48/` | `bench-dsp`, 48 kHz, analog | `micro-3-48k-analog` (`micro-3-48k`) |
| `sweep32/` | `bench-dsp`, 32 kHz, analog, first upsampler | `micro-3-analog` (`micro-3`), at c4026cb8 |
| `fast48/`, `fast32/` | `bench-dsp` on the fast oscillator | `micro-3-48k`, `micro-3` (`micro-3-48k-fast`, `micro-3-fast`) |
| `factory/` | Factory bench, profiling build | Same labels as `fast48/` and `fast32/` |
| `boot/` | Boot logs with the stack peak, engine built by value | |
| `inplace/` | Boot logs and `bench-dsp` d12 after in-place construction | `micro-3`, `micro-3-analog` |
| `null/` | Host null at 32 kHz | |

```sh
cd bench/2026-12-09-micro-3
./build-bench.sh fast32 micro-3 12                       # bench-dsp ELF
BIN=bench-factory-banks ./build-bench.sh factory micro-3 12 audio-profiling,bench-factory-banks
../../hardware/daisy/board-lock.sh ./run-elf.py <elf> <log> 5400
./factory-summary.py factory/logs/*.log
./table.py fast32 micro-3-fast
cargo run --release -p synth-tools --features synth-prophet/downsampling-3-2 \
  --bin control_divisor_null -- <Rev2_Programs_v1.0.syx> ota-lite 12
```
