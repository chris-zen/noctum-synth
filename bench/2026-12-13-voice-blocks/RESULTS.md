# Voice block layouts

Daisy Seed 1.1 (480 MHz), 2026-12-13, uncommitted tree on
`claude/beautiful-cannon-df9893`, all at `opt-level = 3` without ITCM. Figures
are percent of the block budget. No run had an overrun. Tables come from
`compare.py <old> <new>`.

- Micro 4 (four one-voice blocks, one layer) against `micro-4-block-2` (two
  two-voice blocks, two layers, so Stack and Split play both).
- Micro 6 (six one-voice blocks, two layers) against `micro-6-block-3` (two
  three-voice blocks, two layers).

## Factory bank (174 Normal, 266 Stack, 72 Split programs)

| Programs | Micro 4 typical | block-2 | worst | block-2 |
| --- | --- | --- | --- | --- |
| Normal, steady | 42.8 | 39.0 (-9 %) | 62.8 | 56.6 |
| Stack/Split, steady | 43.6 | 48.3 (+9 %) | 66.5 | 73.3 |
| all scenarios | 43.3 | 44.5 (+3 %) | 72.6 | 74.9 |

| Programs | Micro 6 typical | block-3 | worst | block-3 |
| --- | --- | --- | --- | --- |
| Normal, steady | 43.0 | 39.0 (-10 %) | 73.4 | 65.4 |
| Stack/Split, steady | 50.6 | 48.1 (-6 %) | 73.4 | 72.0 |
| all scenarios | 48.0 | 45.0 (-7 %) | 86.8 | 82.1 |

## `bench-dsp`

| Case | Micro 4 | block-2 | Micro 6 | block-3 |
| --- | --- | --- | --- | --- |
| idle | 9.4 | 13.4 | 9.3 | 15.0 |
| U1-001, one note | 29.6 | 27.8 | 21.3 | 25.8 |
| U1-001, four notes | 49.2 | 45.1 | 43.6 | 42.4 |
| worst block | 66.3 | 63.0 | 66.5 | 66.4 |

Median change over all cases: block-2 -5.7 %, block-3 -5.8 %.

## Reading

Wider blocks cost less when their voices are playing and more when idle or with
one note, because a block renders every lane. Micro 6 gains in every program
mode. Micro 4's Stack/Split figure is higher partly because it then plays two
layers, which it did not before.
