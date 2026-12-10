# Analog Rev2 oscillator optimisation: results

Branch `claude/osc-opt-658f02`, 2026-12-10. Board: Daisy Seed (STM32H750, 480 MHz),
budget 320,000 cycles per 32-frame block.

## What there is

- A new source engine, **Analog Fast** (`engine-analog-fast`; id `analog-fast`), behind its
  own feature in synth-core (`fast-analog-oscillator`), synth-prophet and the firmware.
  - It was first committed as a bit-exact copy of the analog Rev2 engine (`ec4b2617`), then
    optimised (`63c4cd4f`).
  - The analog Rev2 engine is untouched and still selectable.
- Makefile models `micro-4-fast`, `micro-3-probe-fast` and `micro-1-fast`: the base models
  with the fast engine.
- The host null tool `synth-tools` `osc_engine_null`: the fast engine against the analog one,
  over every factory program.
- The bench scripts, logs and summaries are in `plans/osc-opt/bench/`; ELF hashes are in
  `elf-sha256.txt`.

## What changed (v1, kept)

The analog oscillator did per-sample work that only changes when a control value changes.
The fast oscillator moves it to the control tick.

| Per-sample work in the analog engine | Fast engine |
|---|---|
| Slop drift `advance` (per-element loops) and `refresh_effective_frequency` (includes the correction transition and `pulse_blep.set_phase_inc`) | Drift is accumulated at the control tick, with one multiply per elapsed sample, so it is bit-exact with the per-sample version. The increment and its terms are refreshed there. |
| `wrap_subsample_offset`: a vector divide on every oscillator, every sample | Computed only for the sync master, as a multiply by a reciprocal prepared at control rate |
| BLEP window, `2047/window` and `1/dt`, per sample | `IncrementTerms`, prepared at control rate |
| Phase wrap through `floor` | One compare and subtract |
| Sub oscillator `set_phase_inc` each sample whenever slop is on | Follows osc 1's increment at the control tick |
| Waveform computed for muted oscillators | Skipped when the level is 0; sub and noise are skipped when off |

`AnalogOscillator::render_audio` compiled to 6 KB out of line with 20 `vdiv`. The fast table
path has no divide per sample.

## Measured cost (production builds, raw block cycles)

Method: `bench-dsp`, base and v1 alternating, 3 runs each, all under `board-lock.sh`; the
figure is the median of the run averages. Full tables: `bench/summary-base-v1-prod.md`.

| Config | Case | analog | fast | change | max analog → fast |
|---|---|--:|--:|--:|--:|
| **Micro 4** (24 kHz, 4 lanes, d8) | idle | 71,601 | 51,762 | −19,839 (−28 %) | 73,707 → 54,053 |
| | U1-001 four notes | 151,825 | 110,564 | **−41,261 (−27 %)** | 154,563 → 112,963 |
| | hard sync | 85,772 | 65,622 | −20,150 (−23 %) | |
| | route-saturation + reverb | 169,185 | 142,978 | −26,207 (−15 %) | 182,463 → 151,651 |
| | control-burst-routes-8 | 208,332 | 181,118 | −27,214 (−13 %) | 222,386 → 190,064 |
| **48 kHz 4-lane probe** (micro-3-probe, d8) | idle | 132,676 | 99,466 | −33,210 (−25 %) | |
| | U1-001 four notes | 291,299 | 220,587 | **−70,712 (−24 %)** | 295,198 → 224,260 |
| | hard sync | 163,827 | 126,303 | −37,524 (−23 %) | |
| | route-saturation + reverb | 311,387 | 278,459 | −32,928 (−11 %) | 335,389 → 292,982 |
| | control-burst-routes-8 | 322,682 | 289,308 | −33,374 (−10 %) | 346,592 → 304,246 |
| **Micro 1** (48 kHz, 1 lane, d2) | idle | 72,398 | 63,998 | −8,400 (−12 %) | |
| | U1-001 four notes | 183,110 | 171,932 | **−11,178 (−6 %)** | 185,784 → 174,382 |
| | control-burst-routes-8 | 247,247 | 233,271 | −13,976 (−6 %) | 252,396 → 236,871 |

On the 48 kHz probe every scenario now fits the budget on average. The control-burst maxima
(~304k) are still near the limit, and that time is the control burst, not the oscillator.

## Per stage (profiling builds, 2 alternating runs each)

The oscillator stage covers `source.render_audio` only. `OscillatorControl` (the control
column) runs in `update_control`, outside it. "Rest" is the oscillator stage minus its
waveform and mix hooks: the part the profiler does not attribute. Full tables:
`bench/summary-base-v1-prof.md`.

| Config, U1-001 four notes | analog osc | fast osc | control | waveform | mix | rest |
|---|--:|--:|--:|--:|--:|--:|
| Micro 4 | 72,210 | 31,693 | 2,914 → 8,034 | 22,196 → 16,474 | 12,138 → 7,017 | 37,877 → 8,202 |
| 48 kHz probe | 146,010 | 63,926 | 5,776 → 16,442 | 45,692 → 33,858 | 23,304 → 14,513 | 77,014 → 15,554 |
| Micro 1 | 50,099 | 28,986 | 8,057 → 21,418 | 14,738 → 11,216 | 7,100 → 6,428 | 28,260 → 11,341 |

The oscillator stage plus its control stage gives the net saving. On the probe that is
151.8k → 80.4k, the same −71k the production build shows. Control grows because the slop
drift is now advanced there: one multiply per elapsed sample per element, kept for exactness.

### The ~70k unattributed cycles

On the probe, the analog engine spent 77k cycles per block outside the waveform and mix
hooks; even idle it spent 34k. That cost was per-sample bookkeeping that never entered a
hooked section:

- slop advance and the full frequency refresh, for both oscillators and the sub;
- the sub-sample-offset divide on every oscillator;
- the floor-based phase wrap;
- the BLEP window and table-scale math.

All of these ran per sample, per element, inside `render_audio`. Moving them to the
control tick takes "rest" from 77k to 16k; the remaining ~15k is phase accumulation,
sync/sub/noise plumbing and the per-sample hook overhead itself.

## Sound: fast against analog (host null test)

`osc_engine_null`, 48 kHz, divisor 8, OTA-lite filter, all 512 factory programs, notes
48/55/64/72 held 1 s plus 0.5 s release. Residual is the difference relative to the analog
engine's output.

| | bit-exact | median | p90 | p99 | worst |
|---|--:|--:|--:|--:|--:|
| Slop off | 153 / 512 | −139.6 dB | — | −101.1 dB | −76.1 dB (Atonal Bells) |
| Slop as programmed | 102 / 512 | −134.1 dB | −113.1 dB | −94.3 dB | −55.0 dB (Percutron X) |

- Without slop the differences are float rounding (reciprocal multiply instead of divide).
- With slop, the drift is applied up to one control tick late, so phases part very slowly.
  - The worst case, Percutron X, has full slop and osc 2 a triangle at +72 semitones with
    glide.
  - The two engines drift apart but stay on pitch. The drift itself is bit-exact.
- Unit tests in `rev2_fast.rs` require < −90 dB without slop (4 waveform pairs × sync ×
  divisor 1/8) and < −40 dB with full slop.

## Tried and not kept

**v2: Q32 integer phase plus a 16-bit BLEP table** (`056ed1b9`, reverted in `ab1bb61b`).

- The phase is a u32 that wraps by carry, edges are integer compares, the table index comes
  from one `UMULL`, and the table is 8 KB instead of 16 KB.
- Production, cache on, against v1:
  - U1-001 four notes: −2.3 % on Micro 4, −4.0 % on the probe, **+3.8 % on Micro 1**;
  - control bursts: +1.4 % (Micro 4), +4.7 % (Micro 1).
- With the instruction cache off (independent of code layout), U1-001 four notes changes:

  | Micro 4 | 48 kHz probe | Micro 1 |
  |--:|--:|--:|
  | 0.0 % | −0.3 % | +3.7 % |

  Bare single-oscillator cases gain about 3 %; control bursts lose 1–3 %.
- The q32 phase also stops nulling against the analog engine (median −56 dB, worst −2.5 dB on
  Atonal Bells). Its f32 accumulator rounds differently, which shifts the phase visibly at low
  notes.
- No gain, and it no longer matches the analog sound, so it is reverted. The summaries are in
  `bench/summary-v1-v2-prod*.md`.

**M7 DSP-extension SIMD (i16x2 `SMLAD`/`QADD16`)** was not built, for these reasons:

- A 16-bit phase increment has ~0.37 Hz resolution at 24 kHz, about 12 cents at low notes,
  so the phase must stay 32-bit and cannot pack two to a register.
- The mix and output must be f32 for the filter, so every sample would pay int↔float
  conversions on the way in and out.
- The only i16 data that fits is the BLEP table. Its lookup is a gather, one element at a
  time, which `SMLAD` does not help.
- The v2 measurement shows the integer path alone is break-even, so adding conversions to
  it can only cost more.

This agrees with the earlier failed attempt: on this core the FPU is not the bottleneck;
redundant per-sample work was.

## What the rate sessions can count on

Switching the source engine from `analog-rev2` to `analog-fast` saves, per 32-frame block:

| Config | U1-001 four notes | worst control burst | idle |
|---|--:|--:|--:|
| Micro 4 (24 kHz, 4 lanes) | **~41k (−27 %)** | ~27k (−13 %) | ~20k |
| 48 kHz, 4 lanes (Micro 3/6 class) | **~70k (−24 %)** | ~33k (−10 %) | ~33k |
| Micro 1 (48 kHz, 1 lane) | **~11k (−6 %)** | ~14k (−6 %) | ~8k |

- Budget with the lower bound: about −30k on 48 kHz 4-lane and −20k on Micro 4 for anything
  heavier than idle.
- The saving scales with sample rate × lanes, since the removed work was per sample per
  element.
- Variance: cache placement moves totals ±3–5 %, so re-measure after unrelated firmware
  changes.

## Sound-identical changes in the analog engine itself

The analog Rev2 engine (`AnalogOscillator`) also takes the subset of the work that does not
change a single output sample:

- the sync sub-sample offset (a divide on every element) is computed only on a sample where
  some element wraps; otherwise it is zero, as before;
- `1 / sample_rate` is kept instead of divided out on every per-sample frequency refresh;
- a switched-off oscillator skips its waveform when nothing the waveform updates is read
  later (no correction transition running, no polyBLEP triangle integrator); its output
  was multiplied by zero.

Excluded on purpose: slop at control rate and reciprocal multiplies (both change the
output slightly), and a floor-free phase wrap. The wrap was exact but cost more on the M7
than the floor (hard sync +2 to +3 %), so it was dropped. The bandlimiting stays table BLEP.

**Bit-exactness:** `osc_engine_null` with `OSC_NULL_DUMP` renders every factory program
with the analog engine before and after. 16 sets were compared sample by sample: 48 kHz
at divisors 8, 2 and 1, and 24 kHz at divisor 8; slop on and off; host SIMD math and the
Micro's fast-math. In all 16, 0 samples differ, not even in the sign of a zero.

**Cost** (cycles per block):

| Config | Case | Cache off, 2 runs | Production, 3 runs |
|---|---|--:|--:|
| Micro 4 | U1-001 four notes | −1,820 (−0.9 %) | 151,805 → 149,887 (−1.3 %) |
| | four-note osc1 pulse | −10,746 (−8.9 %) | −7,965 (−9.9 %) |
| | idle | −6,968 (−6.2 %) | −6,514 (−9.1 %) |
| 48 kHz probe | U1-001 four notes | −5,030 (−1.3 %) | 291,306 → 289,471 (−0.6 %) |
| | four-note osc1 pulse | −20,716 (−8.9 %) | −11,212 (−7.4 %) |
| | idle | −11,291 (−5.3 %) | −9,626 (−7.3 %) |
| Micro 1 | U1-001 four notes | −2,864 (−1.1 %) | 183,135 → 181,935 (−0.7 %) |
| | hard sync | −1,174 (−0.9 %) | +2,242 (+2.7 %) |

- The cache-off figures are the change itself.
- The production column also moves with code placement: Micro 1 dual-oscillator and hard
  sync read +2 to +3 % with the cache on, but −1 % with it off.
- Patches with an oscillator switched off gain 6–10 %. U1-001, with both on, gains
  about 1 %.
- Most of the analog engine's cost is the per-sample slop refresh. It can only move to the
  control tick by changing the output, which the fast engine does.

Tables: `bench/summary-base-exact-prod.md` (production) and
`bench/summary-base-exact-prod-icache-off.md`. The cache-off column comes from the
`varAnc` build, which has the same arithmetic as the committed code.

## Possible next steps (not done)

- Slop drift at control rate costs 8–16k cycles of control with U1-001. A cheaper drift
  model would remove most of it but break exactness with the analog engine; it needs the
  user's call on sound.
- The mix (7–15k on U1-001) is now mostly modulation-routed level math; it could be
  prepared at control rate as well.
- If the fast engine is adopted, make it the default for the Micro models and retire the
  analog engine from the firmware build.
