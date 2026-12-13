# Lane widths on Micro 4 and Micro 6

Daisy Seed 1.1 (480 MHz), 2026-12-13, uncommitted tree on
`claude/beautiful-cannon-df9893`, with the memory layout of
`../2026-12-13-memory-layout/`. Adopted: two layers on both models, two voices
to a block in 2 lanes on Micro 4 and three in 3 lanes on Micro 6. Figures are percent of the block budget; lower
is better. No run had an overrun. `variants.txt` holds the feature sets; the
"before" rows are the `final-*` logs of `../2026-12-13-memory-layout/`.
Compare logs with `../2026-12-13-voice-blocks/compare.py <old> <new>`.

The Cortex-M7 has no floating-point SIMD: with `fast-math` a register of N lanes
is `[f32; N]`, so wider registers save per-voice overhead, not arithmetic.

## Micro 6 (two layers)

| Layout | Factory typical | worst | `bench-dsp` median | idle | U1-001, four notes |
| --- | --- | --- | --- | --- | --- |
| before: six blocks of 1 voice | 47.1 | 84.4 | 0 % | 9.3 | 40.8 |
| two blocks of 3 voices, 1 lane | 39.7 | 72.0 | -8.8 % | 14.5 | 36.9 |
| two blocks of 3 voices, 3 lanes | 36.7 | 65.3 | -20.9 % | 12.5 | 34.2 |

## Micro 4

| Layout | Layers | Factory typical | worst | `bench-dsp` median | idle | U1-001, four notes |
| --- | --- | --- | --- | --- | --- | --- |
| before: four blocks of 1 voice | 1 | 42.2 | 68.0 | 0 % | 9.4 | 44.3 |
| two blocks of 2 voices, 1 lane | 2 | 39.9 | 64.2 | -6.2 % | 13.2 | 38.7 |
| two blocks of 2 voices, 2 lanes | 2 | 38.5 | 62.2 | -14.4 % | 11.8 | 37.3 |
| two blocks of 2 voices, 2 lanes | 1 | 35.1 | 56.6 | -14.9 % | 11.7 | 37.1 |
| one block of 4 voices, 4 lanes | 1 | 31.0 | 52.4 | -21.3 % | 17.2 | 33.7 |

A two-layer build plays both layers of Stack and Split programs (338 of the 512
factory programs), so compare across layer counts on Normal programs:

| Normal programs, steady | typical | worst |
| --- | --- | --- |
| Micro 4 before | 41.8 | 60.1 |
| 2 voices, 2 lanes, 2 layers | 34.3 | 48.7 |
| 2 voices, 2 lanes, 1 layer | 34.1 | 48.4 |
| 4 voices, 4 lanes | 30.1 | 42.6 |

## Lanes alone (same blocks and code placement)

| | `bench-dsp` median | factory typical | worst |
| --- | --- | --- | --- |
| Micro 4, 1 to 2 lanes | -9.6 % | -3 % | 64.2 to 62.2 |
| Micro 6, 1 to 3 lanes | -13.3 % | -8 % | 72.0 to 65.3 |

The rest of the gain over the current layouts comes from fewer, larger blocks.

## Notes

- Builds with three or four voices to a block keep the control-rate update in
  AXI SRAM, as it does not fit ITCM (`firmware/build.rs`); the others run it
  from ITCM.
- A block renders all its voices, so idle and, with four lanes, a single note
  cost more.
- Booted as full firmware, stack peak at start-up: 43,652 of 47,936 bytes
  (Micro 6 before), 44,524 of 51,008 (Micro 6, 3 lanes), 43,952 of 53,376
  (Micro 4, 2 lanes, 2 layers), 47,980 of 60,352 (Micro 4, 4 lanes). The wide layouts were not played through MIDI or listened to.
