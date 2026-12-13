# Micro 3: one 3-lane block

Daisy Seed 1.1, 2026-12-13, same setup as `RESULTS.md`. Percent of the block
budget; no overruns.

Adopted: one block of 3 voices in 3 lanes
(`fast-math,wide-3,voice-block-3,voice-packs-1,downsampling-3-2,filter-ota-lite,engine-analog-fast,reverb-fdn8,screen`),
from three blocks of 1 voice (`wide-1,voice-block-1,voice-packs-3`, the rest the
same).

| Layout | Factory typical | worst | `bench-dsp` median | idle | U1-001, four notes |
| --- | --- | --- | --- | --- | --- |
| before: three blocks of 1 voice | 37.4 | 62.0 | 0 % | 13.1 | 35.2 |
| one block of 3 voices, 3 lanes | 29.8 | 50.5 | -14.3 % | 18.0 | 30.7 |

Logs: `micro-3-wide-1-*.log` and `micro-3-wide-3-*.log`.
