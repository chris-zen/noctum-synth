# Triangle functions in ITCM

Daisy Seed 1.1, 2026-12-13. `check-layout --calls` showed ITCM code calling
`triangle` of `FastAnalogOscillator` (Micro 3, 6) and `AnalogOscillator`
(Micro 4) in AXI SRAM. Both are now `#[audio_rate]`. Micro 1 inlines it.

Before: `../2026-12-13-lanes/` (same layouts). No overruns.

| Profile | `bench-dsp` median | factory typical | factory worst | best program, steady |
| --- | --- | --- | --- | --- |
| `micro-3` | +0.5 % | 29.8 to 29.9 | 50.5 to 50.6 | -9.3 % |
| `micro-4` | +0.4 % | 38.5 to 38.4 | 62.2 to 62.5 | -1.6 % |
| `micro-6` | +0.7 % | 36.7 to 36.7 | 65.3 to 65.6 | -9.3 % |

Totals are unchanged within the run-to-run and placement noise. One factory
program is 9 % faster on Micro 3 and Micro 6, probably one that plays triangles.
The marks stay: nothing that runs every sample should be outside ITCM.
