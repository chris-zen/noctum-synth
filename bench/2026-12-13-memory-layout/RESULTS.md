# Memory layout of the Micro firmware

Daisy Seed 1.1 (480 MHz), 2026-12-13, uncommitted tree on
`claude/beautiful-cannon-df9893`. Figures are percent of the 320,000-cycle
block budget from `bench-dsp` (production build) and `bench-factory-banks`.
No run had an overrun. Compare logs with
`../2026-12-13-voice-blocks/compare.py <old> <new>`.

## Change

- Engine per-sample code in ITCM (`opt-*-itcm-*` logs).
- `noctum-micro` built at `opt-level = 2` instead of 3.
- Screen, SysEx and program storage code in D2 SRAM (`final-*` logs).

## `bench-dsp`, median change over all cases, against level 3 without ITCM

| Build | Micro 4 median | worst | Micro 6 median | worst |
| --- | --- | --- | --- | --- |
| level 3 | 0 % | 66.3 | 0 % | 67.5 |
| level 2 | -1.5 % | 64.7 | +7.4 % | 73.1 |
| level "s" | +7.2 % | 70.0 | +6.1 % | 68.9 |
| ITCM, level 3 | -6.2 % | 61.8 | -3.2 % | 63.6 |
| ITCM, level 2 | -4.3 % | 61.7 | -3.9 % | 64.3 |
| ITCM, level "s" | +1.8 % | 66.6 | -0.5 % | 65.9 |
| final (ITCM, level 2, D2) | -4.3 % | 61.7 | -3.9 % | 64.3 |

## Factory bank, final against the layout without ITCM (level 3)

| | Micro 4 before | after | Micro 6 before | after |
| --- | --- | --- | --- | --- |
| typical, all scenarios | 43.3 | 42.2 | 48.0 | 47.1 |
| worst | 72.6 | 68.0 | 86.8 | 84.4 |

4,093 and 4,094 of 4,096 result lines arrived; RTT dropped the rest.

## Image size

Micro 6 with the front panel: 478,928 bytes before, 335,520 after, of the
491,520 the bootloader copies. D2 code: 98,084 bytes. ITCM: 49,520 of 65,536.

The smaller `noctum-micro` at level "s" would save about 70 KB more than level 2
and is not needed now.

## Models that do not fit ITCM

With level 3 layouts of 2026-12-13, ladder, SVF, OTA cascade and three- or
four-voice blocks overflow ITCM by 7 to 15 KB. `firmware/build.rs` leaves their
`update_control` functions in AXI SRAM. These models link but were not
benchmarked in this layout.
