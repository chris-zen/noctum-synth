# Micro 6 study: six voices at 24 kHz DSP

2026-12-09/10, Daisy Seed (STM32H750, 480 MHz), 320,000 cycles per 32-frame block.
Branch `claude/micro-6-1cbf77`, rebased on `main` at 98574f1f. Not pushed.

## Answer

**It runs, but misses the 75 % goal.** Six scalar voice packs, the fast
oscillator and **control divisor 16**:

| | Micro 6 | Goal / Micro 4 |
|---|--:|--:|
| Worst factory block (profiling build) | **86 %** | goal 75 %; Micro 4: 72 % |
| Factory programs with a block over 75 % | 61 of 512 | 0 |
| Deadline misses: factory bench and live stress | 0 | 0 |
| Boot stack headroom | 36 % | goal 25 % |
| Stack headroom after live stress | 32 % | goal 25 % |

Heavy patches alone reach 81-82 % with six notes held, so no burst fix can meet
75 %. That needs cheaper DSP, or one voice less (about 70 % for those patches by
a linear estimate, not measured).

## Voice layouts

| Layout | Model (`-fast` = `engine-analog-fast`) | Voices rendered | Engine size |
|---|---|---|--:|
| A: two 4-lane packs | `micro-6`, `micro-6-fast` | 8 lanes, 2 never used | 23.8 KB |
| B: six scalar packs | `micro-6-scalar`, `micro-6-scalar-fast` | 6 | 24.3 KB |

- A 4-lane block plus two scalar packs is not possible: the block shape is a
  compile-time feature of `synth-core`.
- B is cheaper than A at idle and with one or six notes held, and needs no
  voice cap. (In the control-burst case at d8, A is 1 point cheaper.)

## bench-dsp (production build)

Average / max, % of the block budget. "four-notes" cases hold **six** notes here
(`bench-six-notes`). `micro-4-fast` is the four-note reference.

| Model | d | idle | U1-001-one-note | U1-001-four-notes | representative-worst-case-off | four-note-route-saturation-reverb | control-burst-routes-8 | worst case (max) | overrun cases |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| micro-4-fast | 8 | 17 / 18 | 35 / 36 | 37 / 37 | 33 / 34 | 47 / 50 | 59 / 62 | 62 control-burst-routes-8 | 0 of 64 |
| micro-6 | 8 | 21 / 22 | 48 / 49 | 80 / 82 | 60 / 62 | 88 / 96 | 91 / 99 | 99 control-burst-routes-8 | 0 of 64 |
| micro-6 | 16 | 20 / 20 | 43 / 44 | 70 / 71 | 55 / 58 | 80 / 88 | 88 / 96 | 96 control-burst-routes-8 | 0 of 64 |
| micro-6 | 32 | 19 / 20 | 41 / 44 | 66 / 71 | 54 / 57 | 83 / 98 | 87 / 102 | 102 control-burst-routes-8 | 4 of 64 |
| micro-6 | 64 | 19 / 20 | 39 / 44 | 64 / 72 | 53 / 57 | 81 / 105 | 84 / 108 | 108 control-burst-routes-8 | 9 of 64 |
| micro-6-fast | 8 | 19 / 19 | 39 / 39 | 62 / 63 | 49 / 51 | 75 / 80 | 80 / 85 | 85 control-burst-routes-8 | 0 of 64 |
| micro-6-fast | 16 | 18 / 18 | 33 / 34 | 52 / 53 | 46 / 47 | 67 / 72 | 80 / 85 | 85 control-burst-routes-8 | 0 of 64 |
| micro-6-fast | 32 | 17 / 18 | 31 / 34 | 47 / 53 | 44 / 47 | 75 / 90 | 86 / 101 | 101 control-burst-routes-8 | 1 of 64 |
| micro-6-fast | 64 | 17 / 18 | 29 / 34 | 45 / 54 | 43 / 47 | 71 / 99 | 75 / 102 | 102 control-burst-params-8 | 6 of 64 |
| micro-6-scalar | 8 | 10 / 11 | 32 / 32 | 71 / 72 | 50 / 51 | 77 / 81 | 87 / 91 | 91 control-burst-routes-8 | 0 of 64 |
| micro-6-scalar-fast | 8 | 10 / 10 | 26 / 27 | 55 / 55 | 44 / 45 | 68 / 71 | 81 / 83 | 83 control-burst-routes-8 | 0 of 64 |
| micro-6-scalar-fast | 16 | 10 / 10 | 23 / 23 | 45 / 46 | 40 / 41 | 60 / 62 | 72 / 74 | 74 control-burst-routes-8 | 0 of 64 |
| micro-6-scalar-fast | 32 | 9 / 10 | 21 / 23 | 41 / 46 | 39 / 41 | 66 / 78 | 78 / 90 | 90 control-burst-routes-8 | 0 of 64 |
| micro-6-scalar-fast | 64 | 9 / 10 | 20 / 23 | 38 / 46 | 38 / 41 | 63 / 89 | 75 / 101 | 101 control-burst-routes-8 | 1 of 64 |

- The fast oscillator saves 16-18 points on U1-001 with six notes.
- **Divisor 16 is the best.** A block is 16 DSP samples, so d16 is one control
  tick per block. Above it the average keeps falling, but the worst block rises.
  The cause of that rise was not investigated.

## bench-dsp after the rebase

The table above was taken before the rebase. Rerun on `main` for the candidate
(d16): six-note U1-001 47 %, route saturation 63 %, control-burst-routes-8 75 %.
Code placement moves these by a few points.

## Memory (DTCM, 128 KB)

Before `main`, the firmware hard-faulted at boot: the engine was built by value,
needing about 94 KB of a 59 KB stack. `main` now builds it in place (593880d2,
from the Micro 3 work), and Micro 6 boots:

| | Stack | Peak | Headroom |
|---|--:|--:|--:|
| Diagnostics build, boot | 58,944 B | 37,804 B | 36 % |
| Profiling build, after live stress | 56,768 B | 38,712 B | 32 % |

The benches still needed two changes for more than one pack: `bench-dsp`'s
scenario runners are out of line, and `bench-factory-banks` runs its scenarios in
their own frame.

## One-block bursts

`bench-dsp` now times these (d16, six packs, before the fixes):

| | Cycles | % of block |
|---|--:|--:|
| One note-on | 2.9k | 1 % |
| Program applied to the live voices | 106k | 33 % |
| `VoicePool::new` | 209k | 65 % |
| Topology commit block, 0 / 6 keys held | 261k / 272k | 82 % / 85 % |

For comparison, the commit block is 133k on Micro 4 and 146k on Micro 3.
Note-ons were never the problem; the voice-pool rebuild was.

Two fixes in `synth-prophet` (c4cd53ce):

1. **No rebuild for mode or split point on a one-layer engine.** Such an engine
   routes every note to the edit layer, and the control messages already knew
   that, but `apply_patch_owned` rebuilt the pool when a program's mode or split
   point differed. This changes every single-layer engine, so every Micro: held
   notes now continue through such a program change instead of restarting.
2. **Optional two-block commit** (`set_staged_topology_commit`, on for Micro 6
   only): reset the pool in one silent block, apply the program and the held keys
   in the next. The commit block drops to 205k (64 %). One extra silent block is
   0.67 ms.

`synth-prophet` tests pass, with two new ones for these.

## Factory bench

`micro-6-scalar-fast` at d16, six notes, profiling build, all 512 programs,
summarised with `factory-summary.py`. A few lines at the end of each log are
lost over RTT, sometimes including "complete".

### After the fixes

4093 cases, 512 programs, overrun blocks: 0

| Scenario | worst max | worst p99 | programs max > 75 % | max > 80 % | p99 > 75 % |
|---|--:|--:|--:|--:|--:|
| transition | 85 % | 85 % | 26 | 9 | 26 |
| layer-a-attack | 84 % | 78 % | 20 | 6 | 5 |
| layer-a-steady | 82 % | 75 % | 1 | 1 | 0 |
| layer-a-controls | 82 % | 80 % | 10 | 2 | 5 |
| edit-transition | 86 % | 87 % | 34 | 12 | 34 |
| layer-b-steady | 81 % | 80 % | 1 | 1 | 1 |
| layer-b-controls | 72 % | 72 % | 0 | 0 | 0 |
| mode-transition | 70 % | 70 % | 0 | 0 | 0 |
| **any** | 86 % | 87 % | 61 | 23 | 54 |

Slowest: bank 3 program 64 edit-transition 86 %, bank 2 program 16 transition 85 %, bank 3 program 15 transition 85 %, bank 2 program 86 transition 84 %, bank 4 program 117 layer-a-attack 84 %

### Before the fixes

On the pre-rebase base: worst 93 %, all 512 programs over 75 % (the edit-layer
switch alone: 92 %). Log: `factory/micro-6-scalar-fast-d16.log`.

### What is still over 75 %

From a second run that logged each slow block (temporary instrumentation):

- **The first rendered block after a program is applied**, after a program change
  (25 programs) or a layer switch (33 programs), up to 86 %. No single effect type
  explains it; hard sync is over-represented. Cause not found.
- **Heavy patches themselves.** Held chords reach 81-82 % on "Amato's Elektro"
  (F1-097) and "Kraut Funk" (F4-102). Some attack-window blocks are the same.
- **Control stress**: up to 82 % on 10 programs. Probably the adaptive control
  budget, which lets queued messages use 90 % of the headroom left after
  rendering (not verified).

Micro 4 for reference (d8, analog oscillator, four notes): worst 72 %.

## Live firmware

Profiling build, `micro-stress` over USB: release, sustain and bend floods, an
NRPN dump, 32 edit-buffer programs under a chord (RAM only), then silence.

- 52 profile windows: no over-budget block, no xrun, no fault, no full queue.
- Worst block 256,899 cycles (80 %).
- Output silent after every scenario, so no stuck notes.

## Not checked

- Listening: divisor 16 at 24 kHz is a 1.5 kHz control rate, half of Micro 4's
  (the review's null test at that rate: median -23.4 dB against d1); the fast
  oscillator (`plans/osc-opt/RESULTS.md`); and the two program-change fixes.
- Live play with six voices held on the heavy patches above.

## Second round (2026-12-10): product, divisor 32, two layers

`micro-6` is now a Makefile product (the former `micro-6-scalar-fast`), with
`micro-6-layers` and `micro-6-analog`. The study models are gone; their numbers
above keep the old names.

**Divisor 32 does not help.** Factory worst block 86 % at d32 as at d16, with 64
programs over 75 % against 61 (`main/factory-micro-6-scalar-fast-d32.log`).

**Two layers (`layers-2`), 3 + 3 voices, d16.** Six-note U1-001 in `bench-dsp`:
one layer 45 %, Stack 54 %, Split 54 %. Held-chord average over the factory
programs: median 51 % (one layer 46 %), heaviest 81 % (74 %).

4094 cases, 512 programs, overrun blocks: 0

| Scenario | worst max | worst p99 | programs max > 75 % | max > 80 % | p99 > 75 % |
|---|--:|--:|--:|--:|--:|
| transition | 96 % | 96 % | 72 | 33 | 72 |
| layer-a-attack | 97 % | 85 % | 33 | 15 | 16 |
| layer-a-steady | 82 % | 82 % | 9 | 2 | 8 |
| layer-a-controls | 87 % | 85 % | 24 | 10 | 17 |
| edit-transition | 83 % | 83 % | 19 | 4 | 19 |
| layer-b-steady | 82 % | 82 % | 8 | 2 | 8 |
| layer-b-controls | 84 % | 84 % | 10 | 3 | 9 |
| mode-transition | 97 % | 98 % | 112 | 61 | 112 |
| **any** | 97 % | 98 % | 126 | 68 | 118 |

Slowest: bank 4 program 117 mode-transition 97 %, bank 4 program 117 layer-a-attack 97 %, bank 4 program 117 transition 96 %, bank 2 program 56 mode-transition 93 %, bank 2 program 37 mode-transition 92 %

The slowest program, F4-117 "Fat Batch", is a Stack with a reverb on each layer.
338 of the 512 factory programs are Stack or Split. This factory run holds extra
settling blocks after each program change so the two-layer topology finishes.

Live stress (profiling build): no over-budget block, xrun, fault or stuck note;
worst block 284,786 cycles (89 %). Stack: boot 27 % headroom (diagnostics
build); profiling build 38,584 of 49,920 B after stress, 23 %, under the 25 %
target.

Bench-only changes for two layers: the factory bench builds its engine in place
(by value it overflowed the stack), and `bench-dsp` skips the burst timing.

## Two layers are the default (2026-12-10)

By the user's choice, `micro-6` now builds with `layers-2` (what was
`micro-6-layers` above), and the one-layer build is `micro-6-single`. The
answer table at the top and the 86 % figures describe `micro-6-single`.

The shipping `micro-6` build has a 53,888 B stack: 28 % headroom at the 38,712 B
peak measured on the instrumented builds (the shipping build cannot log its
own). Added a `synth-prophet` test for the two-block layer switch with two
layers.

