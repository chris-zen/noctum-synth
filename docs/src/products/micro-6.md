# Micro 6

**Instrument:** [Prophet Rev2](../instruments/prophet-rev2/overview.md) · **Platform:** [Daisy Seed 1.1](../platforms/daisy.md) · **Voices:** 6

An experimental six-voice variant of the [Micro 4](micro-4.md) with two-layer
playback. It plays without missing a deadline in testing, but its worst block
uses far more of the CPU than the supported models allow.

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

Stack and Split programs play as two layers of **three voices each**, with an
effect per layer. Normal programs get all six voices. Program recall selects
Layer A for editing and Rev2 edit-layer NRPN 4190 selects Layer B.

The `micro-6-single` build instead plays one selected layer with all six voices,
like the other Micro models. It costs less, see below.

## Performance

Share of the audio block budget, over all 512 factory programs with six notes
held (profiling build, on the board, December 2026):

| | `micro-6` | `micro-6-single` |
| --- | --: | --: |
| Held chord, average: median program | 51 % | 46 % |
| Held chord, average: heaviest program | 81 % | 74 % |
| Worst single block | 97 % | 86 % |
| Programs with a block over 75 % | 126 | 61 |
| Missed deadlines, factory bench and live MIDI stress | 0 | 0 |
| Stack headroom at boot (diagnostics build) | 27 % | 36 % |

The supported models aim for a worst block under 75 %. The peaks above that are
mostly the blocks right after a program, layer or mode change; some heavy
programs exceed it while simply holding a chord.

In its profiling build, which has the least free memory, `micro-6` keeps 23 %
stack headroom after live stress, under the 25 % target.

## Build

```sh
cd hardware/daisy
make run-micro-6          # two layers for Stack and Split
make run-micro-6-single   # one layer, six voices
make bench-dsp-micro-6
make bench-factory-banks-micro-6
```

Feature set:
`fast-math,wide-1,voice-block-1,voice-packs-6,layers-2,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4`.
`micro-6-single` leaves out `layers-2`. `micro-6-analog` is `micro-6-single`
with the Rev2 analog oscillator, which costs more; it is there for comparison.

MIDI protocol, program storage, USB audio capture, and physical I/O are shared
with the [Micro 4](micro-4.md).
