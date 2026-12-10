# Micro 6

**Instrument:** [Prophet Rev2](../instruments/prophet-rev2/overview.md) · **Platform:** [Daisy Seed 1.1](../platforms/daisy.md) · **Voices:** 6

An experimental six-voice variant of the [Micro 4](micro-4.md). It plays without
missing a deadline in testing, but its worst block uses more of the CPU than the
supported models allow.

## Audio

Output runs at **48 kHz**. The internal engine runs at **24 kHz** and is brought
to the output rate by a 2:1 half-band interpolator, as on Micro 4. Controls
(envelopes, LFOs and modulation) update every 16 samples, a 1.5 kHz control
rate: half of Micro 4's.

## Sound engine

- Six voices, each in its own scalar voice block.
- **Analog Fast** oscillator: the Rev2 analog oscillator with its slowly
  changing terms computed at the control rate (`engine-analog-fast`).
- **Analog OTA Lite** low-pass filter, as on Micro 4.

## Layers

Like the other Micro models, `micro-6` plays one selected layer of a program
with all its voices. Program recall selects Layer A and Rev2 edit-layer NRPN
4190 selects Layer B.

The `micro-6-layers` build plays Stack and Split programs as two layers of
**three voices each**, with an effect per layer. Normal programs still get all
six voices. It costs more, see below.

## Performance

Share of the audio block budget, over all 512 factory programs with six notes
held (profiling build, on the board, December 2026):

| | `micro-6` | `micro-6-layers` |
| --- | --: | --: |
| Held chord, average: median program | 46 % | 51 % |
| Held chord, average: heaviest program | 74 % | 81 % |
| Worst single block | 86 % | 97 % |
| Programs with a block over 75 % | 61 | 126 |
| Missed deadlines, factory bench and live MIDI stress | 0 | 0 |
| Stack headroom at boot (diagnostics build) | 36 % | 27 % |

The supported models aim for a worst block under 75 %. The peaks above that are
mostly the blocks right after a program, layer or mode change; some heavy
programs exceed it while simply holding a chord.

In the profiling build of `micro-6-layers`, which has the least free memory,
stack headroom falls to 23 % after live stress, under the 25 % target.

## Build

```sh
cd hardware/daisy
make run-micro-6          # one layer, six voices
make run-micro-6-layers   # two layers, three voices each
make bench-dsp-micro-6
make bench-factory-banks-micro-6
```

Feature set:
`fast-math,wide-1,voice-block-1,voice-packs-6,downsampling,filter-ota-lite,engine-analog-fast`,
plus `layers-2` for the two-layer build. `micro-6-analog` uses the Rev2 analog
oscillator instead, which costs more; it is there for comparison.

MIDI protocol, program storage, USB audio capture, and physical I/O are shared
with the [Micro 4](micro-4.md).
