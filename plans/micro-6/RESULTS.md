# Micro 6 study: six voices at 24 kHz DSP

2026-12-09/10, Daisy Seed (STM32H750, 480 MHz), 320,000 cycles per 32-frame block.
Branch `claude/micro-6-1cbf77`, on `claude/osc-opt-658f02` at 0daf19df. Not pushed.

## Answer

**No, not yet.** Two things miss the goal:

1. **The firmware does not boot.** Building the engine overflows the DTCM stack.
2. **The worst factory block is 93 %**, against a goal of 75 % (Micro 4: 72 %).

The best candidate is six scalar voice packs, the fast oscillator and **divisor
16**. It never misses the deadline over the 512 factory programs, and held chords
are mostly within the goal (median program 46 %). What breaks the goal is
one-block bursts: six note-ons at once, and the edit-layer switch.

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

## Memory (DTCM, 128 KB): Micro 6 firmware does not boot

`micro-6-scalar-fast` firmware hard-faults at boot, right after SDRAM init
(stack overflow, caught by flip-link).

| | Micro 4 | Micro 6 B |
|---|--:|--:|
| Statics (`.data` + `.bss` + `.uninit`) | 65.9 KB | 72.1 KB |
| Stack left | 65.2 KB | 59.0 KB |
| `bring_up_engine` frame | 28.5 KB | 54.5 KB |
| Engine constructor frame, nested in it | 19.0 KB | 39.3 KB |

- Sizes are in decimal KB, from the ELF prologues.
- The engine is built by value through several temporaries: an engine 5.8 KB
  larger made these two frames 26 KB and 20 KB larger.
- The constructor and its caller need about 94 KB. Keeping 25 % headroom in
  59 KB means a peak of at most 44 KB.
- Moving the non-audio statics out of DTCM (patch and program-request queues,
  MIDI task pool, sector buffer: about 30 KB) would not be enough on its own.
- The fix is to construct the engine in place in `synth-prophet`
  (a `MaybeUninit` constructor, which brings the first `unsafe` into that code).
  Not done: it is a library design change.
- Layout A was not booted. Its constructor frame is larger (49.6 KB).

The runtime stack peak is therefore **not measured**.

## Bench changes needed for more than one pack

- `bench-dsp` overflowed at `control-burst-params-1`: `main` held an engine under
  the next scenario's frames. Its three scenario runners are now out of line.
- `bench-factory-banks`: the scenarios now run in their own frame, so the
  constructor sits under the engine alone.

## Factory bench

`micro-6-scalar-fast` at d16, six notes, profiling build, all 512 programs.
Summarised from the per-case lines with `factory-summary.py`; the last program's
three layer-B and mode cases and the on-board summary did not reach the log (the
Micro 4 log from the review also lost two).

4093 cases, 512 programs, overrun blocks: 0

| Scenario | worst max | worst p99 | programs max > 75 % | max > 80 % | p99 > 75 % |
|---|--:|--:|--:|--:|--:|
| transition | 85 % | 86 % | 7 | 2 | 7 |
| layer-a-attack | 93 % | 85 % | 358 | 351 | 26 |
| layer-a-steady | 82 % | 76 % | 2 | 1 | 1 |
| layer-a-controls | 83 % | 81 % | 10 | 2 | 5 |
| edit-transition | 92 % | 93 % | 512 | 512 | 512 |
| layer-b-steady | 81 % | 81 % | 1 | 1 | 1 |
| layer-b-controls | 73 % | 72 % | 0 | 0 | 0 |
| mode-transition | 70 % | 70 % | 0 | 0 | 0 |
| **any** | 93 % | 93 % | 512 | 512 | 512 |

Slowest: bank 4 program 38 layer-a-attack 93 %, bank 2 program 22 edit-transition 92 %, bank 1 program 18 edit-transition 92 %, bank 4 program 47 layer-a-attack 92 %, bank 3 program 81 edit-transition 92 %

- Held chords (`*-steady`): 3 cases go over 75 %, worst 82 %. The worst program
  *average* is 75 %.
- `edit-transition`: one block per program near 85 % (median), on every program.
- `layer-a-attack`: six note-ons reach the queue together. The adaptive control
  budget lets queued messages take up to 90 % of the headroom left after
  rendering, which probably explains these peaks (not profiled). Its p99 is over
  75 % on only 26 programs.
- Only d16 was run. d8 costs about 10 points more on held chords in `bench-dsp`.

Reference, same script: Micro 4 at d8, analog oscillator, four notes
(`bench/2026-12-09-micro-review/`): worst 72 %, no program over 75 %.

## What it would take

- Boot: construct the engine in place (see Memory).
- Bursts to 75 %: lower the adaptive budget's 90 % target for this model, so
  note-ons spread over more blocks, and make the layer switch cheaper or split it
  across blocks. Neither was tried.

## Not checked

- Listening. Divisor 16 at 24 kHz is a 1.5 kHz control rate, twice as coarse as
  Micro 4's. The review's null test at 1.5 kHz: median -23.4 dB against d1.
- The fast oscillator's sound (see `plans/osc-opt/RESULTS.md`: median -134 dB
  against the analog engine).
- Live MIDI/USB-audio stress in firmware (it does not boot).
