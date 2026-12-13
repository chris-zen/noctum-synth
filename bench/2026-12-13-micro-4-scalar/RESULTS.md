# Micro 4: four scalar voices instead of one 4-lane block

2026-12-13, Daisy Seed 1.1, `bench-dsp`, production build, control divisor 8,
24 kHz DSP, analog Rev2 oscillator, OTA Lite, FDN 8. Uncommitted tree on top of
`d60f8f10`. One run of each.

The front panel pushed the Micro 4 image 28 KB past its 480 KB boot window.
Four one-voice blocks (`wide-1,voice-block-1,voice-packs-4`) replace one 4-lane
block (`wide-4,voice-block-4`); the firmware then fits with about 13 KB free.

Summary:

- Four voices: 3 to 19 % more cycles (relative), typically 10 %. A factory
  patch goes from 46 to 49 % of the block; the heaviest control burst from 61
  to 64 %.
- Idle and one voice: 30 to 54 % fewer, as unused blocks are not rendered.
- No overruns in either build.

- Factory bank (512 programs): typically 10 % more; worst block 72.6 % against
  66.3 % (bank 4 program 69 in both). No block reaches 85 % and none overruns,
  program changes with notes held included.

Not measured: live firmware with USB and screen.

Cycles as a share of the 320,000-cycle block; raw logs alongside.

| case | 4-lane avg% | scalar avg% | change | 4-lane max% | scalar max% | overruns |
| --- | --- | --- | --- | --- | --- | --- |
| idle | 20.5 | 9.4 | -54% | 21.0 | 9.5 | 0/0 |
| four-note-dual-oscillator-glide | 25.1 | 27.9 | +11% | 25.7 | 28.5 | 0/0 |
| one-note-default | 20.7 | 14.4 | -30% | 21.0 | 14.6 | 0/0 |
| U1-001-one-note | 44.0 | 29.6 | -33% | 44.9 | 30.2 | 0/0 |
| U1-001-four-notes | 45.5 | 49.2 | +8% | 46.1 | 49.9 | 0/0 |
| U1-001-four-notes-effects-off | 39.3 | 44.2 | +13% | 40.0 | 44.8 | 0/0 |
| U1-001-four-notes-flat-osc1-shape | 45.0 | 48.6 | +8% | 45.5 | 49.1 | 0/0 |
| U1-001-four-notes-static-filter | 47.0 | 51.5 | +10% | 47.6 | 52.0 | 0/0 |
| U1-001-four-notes-no-modulation | 37.7 | 39.4 | +5% | 38.4 | 40.0 | 0/0 |
| four-note-osc1-saw | 23.5 | 27.4 | +17% | 23.9 | 27.6 | 0/0 |
| four-note-osc1-triangle | 24.3 | 27.8 | +14% | 24.7 | 28.0 | 0/0 |
| four-note-osc1-sawtri | 24.3 | 26.9 | +10% | 24.7 | 27.2 | 0/0 |
| four-note-osc1-pulse-square | 24.1 | 24.9 | +3% | 24.7 | 25.5 | 0/0 |
| four-note-osc1-pulse-wide | 24.2 | 24.9 | +3% | 24.5 | 25.3 | 0/0 |
| four-note-osc1-pulse-extreme | 24.1 | 24.9 | +3% | 24.7 | 25.5 | 0/0 |
| four-note-osc1-pulse-lfo-unrouted | 24.7 | 26.0 | +6% | 25.2 | 26.4 | 0/0 |
| four-note-osc1-pulse-direct-pwm | 24.9 | 26.2 | +5% | 25.4 | 26.8 | 0/0 |
| four-note-osc1-pulse-dc-shape | 24.8 | 26.1 | +6% | 25.3 | 26.7 | 0/0 |
| four-note-osc1-pulse-pwm | 25.0 | 26.3 | +5% | 25.6 | 26.9 | 0/0 |
| four-note-dual-oscillator | 24.8 | 28.9 | +17% | 25.3 | 29.3 | 0/0 |
| four-note-hard-sync | 26.6 | 30.6 | +15% | 27.0 | 30.8 | 0/0 |
| four-lane-divergent-mips | 23.6 | 27.5 | +16% | 24.0 | 27.7 | 0/0 |
| four-note-pitch-mip-crossing | 29.4 | 34.9 | +19% | 30.0 | 35.3 | 0/0 |
| four-note-filter-static | 23.4 | 27.4 | +17% | 23.9 | 27.6 | 0/0 |
| four-note-filter-lfo-unrouted | 23.9 | 28.5 | +19% | 24.3 | 28.8 | 0/0 |
| four-note-filter-cutoff-dc | 21.8 | 25.4 | +16% | 22.2 | 25.7 | 0/0 |
| four-note-filter-cutoff-direct-lfo | 21.8 | 25.7 | +18% | 22.2 | 26.0 | 0/0 |
| four-note-filter-cutoff-matrix-lfo | 21.8 | 25.7 | +18% | 22.2 | 26.0 | 0/0 |
| four-note-saw-reverb | 32.4 | 35.6 | +10% | 32.8 | 36.0 | 0/0 |
| four-note-triangle-reverb | 33.1 | 36.0 | +9% | 33.6 | 36.4 | 0/0 |
| four-note-pwm-reverb | 34.4 | 34.2 | -1% | 34.9 | 34.8 | 0/0 |
| four-note-cutoff-lfo-reverb | 30.8 | 33.8 | +10% | 31.2 | 34.2 | 0/0 |
| four-note-dual-oscillator-reverb | 33.7 | 37.2 | +10% | 34.3 | 37.8 | 0/0 |
| FX Mix | 33.2 | 37.2 | +12% | 33.7 | 37.7 | 0/0 |
| FX Param 1 | 34.3 | 38.2 | +11% | 34.8 | 38.6 | 0/0 |
| FX Param 2 | 33.7 | 37.6 | +11% | 34.1 | 38.0 | 0/0 |
| four-note-eight-free-routes-reverb | 35.2 | 39.6 | +13% | 36.1 | 40.7 | 0/0 |
| four-note-route-saturation-reverb | 47.8 | 51.0 | +7% | 51.3 | 53.5 | 0/0 |
| effect-transition-control-stress | 33.5 | 36.6 | +9% | 34.7 | 37.6 | 0/0 |
| four-note-self-oscillation-off | 20.2 | 23.4 | +16% | 20.5 | 23.5 | 0/0 |
| four-note-self-oscillation-x2 | 20.2 | 23.4 | +16% | 20.5 | 23.6 | 0/0 |
| four-note-modulation-heavy | 26.5 | 27.3 | +3% | 27.3 | 28.1 | 0/0 |
| Delay Mono | 26.9 | 28.4 | +6% | 27.3 | 28.8 | 0/0 |
| DDL Stereo | 27.8 | 30.3 | +9% | 28.3 | 30.6 | 0/0 |
| BBD | 27.0 | 29.9 | +10% | 27.5 | 30.3 | 0/0 |
| Chorus | 27.4 | 29.3 | +7% | 27.9 | 29.7 | 0/0 |
| Phaser High | 26.2 | 29.1 | +11% | 26.7 | 29.5 | 0/0 |
| Phaser Low | 26.2 | 29.1 | +11% | 26.6 | 29.5 | 0/0 |
| Phaser Mst | 26.2 | 29.1 | +11% | 26.6 | 29.5 | 0/0 |
| Flanger 1 | 27.5 | 29.4 | +7% | 28.0 | 29.8 | 0/0 |
| Flanger 2 | 27.5 | 29.4 | +7% | 28.0 | 29.8 | 0/0 |
| Reverb | 31.0 | 33.1 | +7% | 31.7 | 33.5 | 0/0 |
| Ring Mod | 24.5 | 27.1 | +10% | 24.9 | 27.4 | 0/0 |
| Distortion | 26.0 | 29.4 | +13% | 26.9 | 30.3 | 0/0 |
| HP Filter | 23.6 | 26.2 | +11% | 23.9 | 26.5 | 0/0 |
| representative-worst-case-off | 36.0 | 36.0 | -0% | 36.9 | 37.0 | 0/0 |
| control-burst-params-1 | 48.8 | 51.7 | +6% | 52.4 | 54.3 | 0/0 |
| control-burst-params-2 | 49.4 | 52.4 | +6% | 52.9 | 54.9 | 0/0 |
| control-burst-params-4 | 51.5 | 54.5 | +6% | 54.9 | 56.9 | 0/0 |
| control-burst-params-8 | 53.6 | 56.6 | +6% | 57.2 | 59.2 | 0/0 |
| control-burst-routes-1 | 50.2 | 53.2 | +6% | 53.7 | 55.8 | 0/0 |
| control-burst-routes-2 | 51.8 | 54.6 | +6% | 55.4 | 57.1 | 0/0 |
| control-burst-routes-4 | 54.5 | 57.2 | +5% | 57.9 | 59.6 | 0/0 |
| control-burst-routes-8 | 61.4 | 63.7 | +4% | 64.8 | 66.2 | 0/0 |

## Factory bank

`bench-factory-banks`, same two feature sets, one run of each. It is an
`audio-profiling` build with the D-cache off, so compare the two columns with
each other, not with the table above. The board's summary lines were lost from
both logs; `factory-summary.py factory-wide-4-block-4.log
factory-wide-1-block-1.log` rebuilds these from the per-program lines.

| scenario | 4-lane typical | scalar typical | change | 4-lane worst | scalar worst | >= 85 % (4-lane/scalar) | overruns |
| --- | --- | --- | --- | --- | --- | --- | --- |
| transition | 34.0 | 38.4 | +13% | 66.1 | 72.6 | 0/0 | 0/0 |
| layer-a-attack | 40.3 | 44.5 | +10% | 65.5 | 70.7 | 0/0 | 0/0 |
| layer-a-steady | 39.9 | 43.2 | +10% | 64.5 | 66.5 | 0/0 | 0/0 |
| layer-a-controls | 41.8 | 45.7 | +10% | 66.3 | 72.6 | 0/0 | 0/0 |
| edit-transition | 40.6 | 44.7 | +11% | 64.5 | 71.7 | 0/0 | 0/0 |
| layer-b-steady | 39.8 | 43.4 | +9% | 63.6 | 66.0 | 0/0 | 0/0 |
| layer-b-controls | 41.9 | 45.6 | +10% | 60.6 | 64.3 | 0/0 | 0/0 |
| mode-transition | 40.2 | 43.8 | +10% | 58.5 | 62.2 | 0/0 | 0/0 |

Worst block, 4-lane: bank 4 program 69, layer-a-controls, 66.3 %.

Worst block, scalar: bank 4 program 69, layer-a-controls, 72.6 %.

Program change with notes held (engine work, median / max): 4-lane 28.7 / 31.7 %, scalar 31.8 / 34.1 %.

Cases compared: 4093 of 4096 (the last three of the last program were lost from the log).
