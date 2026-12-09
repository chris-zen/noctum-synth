# Micro 6 study (WIP, paused)

Paused on request until the other explorations (osc-opt, micro-3, micro-4-32k) finish. Board work stopped.

## Layouts
- A (`micro-6`): wide-4 / voice-block-4, `voice-packs-2` (8 lanes, 2 idle), 24 kHz, OTA Lite. Engine 23.8 KB (Micro 4: 18.5 KB).
- B (`micro-6-scalar`): wide-1 / voice-block-1, `voice-packs-6`. Builds; not yet measured.
- Mixed SIMD + scalar packs is not possible: block shape is a compile-time feature.

## bench-dsp, layout A, d8, six notes (production build)
| Scenario | Micro 4 d8 (4 notes) | Micro 6 A d8 (6 notes) |
|---|--:|--:|
| idle | 69.5k (22 %) | 72.7k (23 %) |
| U1-001 chord | 150k (47 %) | 258k (81 %) |
| representative-worst-case-off | - | 189k (59 %) |
| route-saturation-reverb (max) | - | 297k (93 %) |

So the second pack costs about +108k cycles at d8 on U1-001; raising the divisor to 64 should cut it but is not measured yet.
Open issue: layout A's bench-dsp hard-faults at the first `control-burst-params-1` scenario (Micro 4 completes). Cause not found.

## Still to do
bench-dsp d16/d32/d64 (ELFs built in `elf/`, not committed), layout B, bench-factory-banks at best candidate (ELF built for A d8), stack headroom, rerun with osc-opt engine.
