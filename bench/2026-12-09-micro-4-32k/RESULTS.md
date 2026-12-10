# Micro 4 at 32 kHz: results (2026-12-09/10)

**Recommendation: render Micro 4 at 32 kHz with the 3:2 upsampler and
control divisor 32 (1 kHz), on the fast oscillator (`engine-analog-fast`).**
That is the `micro-4-32k` model. Its worst factory block is 73–74 % of the
budget. Bandwidth goes from −3 dB at 10.6 kHz to −3 dB at 15.0 kHz, flat to
13.5 kHz. The cost: the control rate drops from 3 kHz to 1 kHz (host null
median −21 dB, from −30 dB). The margin under the 75 % line is thin, about
1 pp.

36 kHz (4:3) does not fit at any divisor, even on the fast oscillator (80 % at
best). On the analog Rev2 oscillator, neither rate fits (32 kHz: 88 % at best).

Selection rule (from the brief): worst factory block ≤ 75 %, then the highest
DSP rate, then the lowest divisor.

| Rate | Oscillator | d8 | d16 | d24 | d32 | d64 |
|---|---|--:|--:|--:|--:|--:|
| 24 kHz (today) | analog | 71.8 | | | | |
| 24 kHz | fast | 59.5 | | | | |
| **32 kHz** | **fast** | 84.6 | 78.4 / 79.0 | 75.6 | **73.2 / 74.1** | 72.5 |
| 32 kHz | analog | | 93.3 | | 86.8 / 88.4 | 88.3 |
| 36 kHz | fast | | 86.5 | | 80.4 | 80.4 |
| 36 kHz | analog | | | | 98.6 | 98.6 |

Worst factory block, % of 320,000 cycles, `bench-factory-banks` (profiling
build, 512 programs × 8 scenarios, single run each). Where there are two
numbers, the first run used the earlier resampler build and the second the
final code (`final/`). Run-to-run spread is about ±1 pp.

## The resampler

`synth-core/src/dsp/rational_upsampler.rs`: `RationalUpsampler<L, M>`, a
stereo polyphase FIR. It is selected by `downsampling-3-2` (32 kHz) or
`downsampling-4-3` (36 kHz) next to `downsampling` (2:1). The three features
are mutually exclusive, and `RateAdapter` picks the matching one. Each branch has 24
taps, from a Parks-McClellan prototype at `L ×` the DSP rate
([design_resampler.py](design_resampler.py), stop-band weight 30). It
replaces the micro-3 session's `Upsampler3To2`, which used the same band edges
(13.5 / 18.5 kHz). This one has the same response, split channels, four
accumulators per channel and a 4:3 table.

| ratio | DSP rate | taps | MAC / stereo frame | ripple ≤8 kHz dB | ripple ≤12 kHz dB | −1 dB kHz | −3 dB kHz | worst image (content ≤5 / ≤8 / ≤12 kHz) dB | delay ms | board cycles / output frame |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 2:1 half-band (today) | 24 kHz | 15 | 7 | −0.38/+0.01 | — | 9.0 | 10.6 | −53 / −27 / −12 (≤10) | 0.146 | 40 |
| 3:2 polyphase | 32 kHz | 72 | 48 | ±0.02 | ±0.02 | 14.4 | 15.0 | −81 / −81 / −81 | 0.370 | 225 |
| 4:3 polyphase | 36 kHz | 96 | 48 | ±0.05 | ±0.05 | 16.3 | 16.9 | −75 / −75 / −75 | 0.330 | 225 |

- The half-band's "10.5 kHz" is its −3 dB point. It is already 1 dB down at
  9 kHz, and its images are only 27 dB down for content at 8 kHz (12 dB at
  10 kHz). The 3:2 filter is flat to 13.5 kHz and holds 80 dB to the band
  edge. Content between 13.5 and 16 kHz rolls off (−9 dB at 16 kHz), and
  its images fall at 16–18.5 kHz.
- Board cost (`bench-dsp`'s `rate-adapter` case, the output reconstruction
  alone with a stand-in render): 225 cycles per output frame = 7,214 per
  block = 2.2 % of the budget, against 0.4 % for the half-band. The case's
  loop costs ~25 cycles per frame of that. Earlier versions measured 170
  cycles (16 taps, interleaved history), 157 (16 taps, split channels) and
  263 (24 taps, two accumulators). The code is fully unrolled `vldr`/`vmla`
  and load-bound. A cheaper filter would need fewer taps, not a different
  loop.
- DC gain is the equiripple +0.02 dB, not exactly 1: the ripple is centred on
  unity.
- Host tests: `cargo test -p synth-core --lib rational` checks the gain at
  100 Hz–13 kHz, every in-band image, the −3 dB point, the render pattern
  (2 renders per 3 outputs, 3 per 4), and the DC gain on every phase.

## bench-dsp (production build), % of budget

U1-001 four notes (avg) and the worst stress case
(`control-burst-routes-8`, max). Single runs; `sweep-analog/`, `sweep-fast/`,
`final/`.

| Model | Oscillator | Divisor | Control Hz | U1-001 avg | control-burst-routes-8 max |
|---|---|--:|--:|--:|--:|
| micro-4 (24 kHz) | analog | 8 | 3000 | 47.4 | 69.6 |
| micro-4 (24 kHz) | analog | 16 | 1500 | 42.8 | 65.3 |
| micro-4 (24 kHz) | fast | 8 | 3000 | 35.2 | 59.5 |
| micro-4 (24 kHz) | fast | 16 | 1500 | 29.7 | 54.9 |
| micro-4-32k | analog | 8 | 4000 | 63.7 | 89.9 |
| micro-4-32k | analog | 16 | 2000 | 57.2 | 82.3 |
| micro-4-32k | analog | 32 | 1000 | 53.3 | 80.3 |
| micro-4-32k | analog | 64 | 500 | 52.2 | 91.6 |
| micro-4-32k | fast | 8 | 4000 | 50.6 | 81.8 |
| micro-4-32k | fast | 16 | 2000 | 43.2 / 43.1 | 74.8 / 74.5 |
| micro-4-32k | fast | 24 | 1333 | 40.9 | 73.1 |
| micro-4-32k | fast | 32 | 1000 | 39.2 / 39.1 | 72.7 / 72.4 |
| micro-4-32k | fast | 64 | 500 | 37.7 | 87.0 |
| micro-4-36k | analog | 16 / 32 / 64 | | 63.7 / 60.2 / 58.1 | 89.5 / 86.3 / 100.6 |
| micro-4-36k | fast | 16 / 32 / 64 | | 47.5 / 43.3 / 41.3 | 80.9 / 76.9 / 95.4 |

The micro-4 analog d8 baseline (47.4 %) reproduces the December review
(47 %), so the board and build are comparable.

**d64 has worse peaks than d32.** At 32 kHz, divisor 64 runs the control tick
once every 64 frames, so every third 21-frame block carries all the control
work. The average falls, but the worst block rises (87 % against 73 % in
the burst case). Going past d32 buys nothing at the peak. In the factory bench
d64 is no better than d32 (72.5 against 73.2 %).

## Factory banks, worst block detail

[factory-summary.py](factory-summary.py) reads the per-case `FACTORY raw`
lines, because the RTT log drops a few lines per run (4093–4094 of 4096 cases
present; some runs also lost the `FACTORY summary` line). A dropped case could
hide a slightly worse block.

| Config | Worst | Case | Steady-state worst | Adaptive-budget max |
|---|--:|---|--:|--:|
| 32 kHz fast d32 (final) | 74.1 | 2-126 layer-a-controls | 73.1 | 76.2 |
| 32 kHz fast d32 | 73.2 | 2-126 layer-a-controls | 72.7 | 75.9 |
| 32 kHz fast d24 (final) | 75.6 | 3-57 layer-a-attack | 75.0 | 80.8 |
| 32 kHz fast d16 (final) | 79.0 | 3-57 layer-a-attack | 78.2 | — |
| 24 kHz fast d8 | 59.5 | 3-57 layer-a-attack | 58.8 | — |
| 24 kHz analog d8 | 71.8 | 4-69 layer-a-controls | 68.7 | 73.7 |

At 32 kHz d32, the steady-state worst (73 %) is almost the whole worst block:
the remaining load is audio-rate. Its stage profile on the analog
oscillator (bank 4 program 69, 32 kHz) was oscillators 106k, filter 61k,
effects 35k cycles per block.

## Sound: control-rate null (host)

`control_divisor_null` at each DSP rate: the residual of divisor `n` against
divisor 1 at the same rate, 512 factory programs, OTA Lite, held chord and
release. Lower is closer. `null-fast/` (fast oscillator, `NULL_SOURCE=fast`)
and `null-analog/` match to 0.1 dB.

| DSP rate | Divisor | Control Hz | Median dB | p90 dB | Worst dB |
|---|--:|--:|--:|--:|--:|
| 24 kHz (today) | 8 | 3000 | −29.9 | −7.6 | 4.7 |
| 24 kHz | 16 | 1500 | −23.8 | −0.9 | 5.8 |
| 32 kHz | 8 | 4000 | −32.8 | −7.8 | 5.4 |
| 32 kHz | 16 | 2000 | −26.1 | −3.9 | 5.4 |
| 32 kHz | 24 | 1333 | −22.9 | −1.4 | 5.1 |
| **32 kHz** | **32** | **1000** | **−21.2** | **−0.9** | 4.6 |
| 32 kHz | 64 | 500 | −17.5 | +2.1 | 5.7 |
| 36 kHz | 8 / 16 / 32 / 64 | 4500 / 2250 / 1125 / 562 | −32.1 / −26.5 / −21.6 / −17.2 | | |

The residual is a waveform difference, not a listening test. The worst
programs differ by more than their own level at every divisor, from 2 up
(LFO phase, fast envelopes and sync drift as well as zipper). 1 kHz is
about where 24 kHz d16 (1.5 kHz) sits: 2.6 dB further from divisor 1 in the
median, the same at p90. Nobody has listened to it yet: before shipping it,
audition the worst programs (`null-fast/null-32k.txt` lists them) at d32
against today's d8.

## What would buy more margin

- The 32 kHz d32 margin is about 1 pp. A 20-tap branch (−3 dB near 14.7 kHz,
  ~72 dB) would save about 0.4 pp. Cutting effects or filter cost would
  matter more: they are 35k and 61k cycles in the worst block.
- With ~3 pp more, d24 (1.33 kHz) would fit; with ~4 pp, d16 (2 kHz).
- 36 kHz needs about 6 pp more, even at d32.

## Layout and reproduction

| Path | Contents | Built from |
|---|---|---|
| `sweep-analog/`, `factory-analog/`, `adapter-analog/` | Analog oscillator, first (16-tap) resampler | `fed08a57` / `8772a5dd` (before the rebase onto osc-opt) |
| `sweep-fast/`, `factory-fast/` | Fast oscillator, 24-tap resampler with two accumulators | `ce0ee1b2` |
| `adapter-4acc/`, `final/` | Final resampler (four accumulators), 32 kHz d16/d24/d32 | `bb0b91e9` |
| `null-analog/`, `null-fast/` | Host control-divisor null | as above |

ELFs are not committed; `elf-sha256.txt` records each.

```sh
bench/2026-12-09-micro-4-32k/build-fast.sh                 # bench-dsp + factory ELFs
LABEL=sweep-fast bench/2026-12-09-micro-4-32k/run-sweep.sh # each run under board-lock.sh
LABEL=factory-fast bench/2026-12-09-micro-4-32k/run-factory.sh micro-4-32k-d32
bench/2026-12-09-micro-4-32k/factory-summary.py bench/2026-12-09-micro-4-32k/factory-fast/logs/*.log
NULL_SOURCE=fast OUT=null-fast bench/2026-12-09-micro-4-32k/run-null.sh <Rev2_Programs_v1.0.syx>
python3 bench/2026-12-09-micro-4-32k/design_resampler.py   # filter table above
```

`make -C hardware/daisy bench-factory-banks-micro-4-32k` runs the production
divisor (32) directly.
