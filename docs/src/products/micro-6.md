# Micro 6

**Instrument:** [Prophet Rev2](../instruments/prophet-rev2/overview.md) · **Platform:** [Daisy Seed 1.1](../platforms/daisy.md) · **Voices:** 6

An experimental six-voice variant of the [Micro 4](micro-4.md) with two-layer
playback. It plays without missing a deadline in testing, but it has not yet had
the listening and live MIDI testing of the supported models.

## Audio

Output runs at **48 kHz**. The internal engine runs at **24 kHz** and is brought
to the output rate by a 2:1 half-band interpolator, as on Micro 4. Controls
(envelopes, LFOs and modulation) update every 16 samples, a 1.5 kHz control
rate: half of Micro 4's.

## Sound engine

- Six voices in two voice blocks of three, each computed in a 3-lane register.
- **Analog Fast** oscillator: the Rev2 analog oscillator with its slowly
  changing terms computed at the control rate (`engine-analog-fast`).
- **Analog OTA Lite** low-pass filter, as on Micro 4.

## Layers

Stack and Split programs play as two layers of **three voices each**, with an
effect per layer. Normal programs get all six voices. Program recall selects
Layer A for editing and Rev2 edit-layer NRPN 4190 selects Layer B.

## Performance

Share of the audio block budget on the factory bank: all 512 programs, held
notes and the changes around them (profiling build, on the board, December 2026,
`bench/2026-12-13-lanes/RESULTS.md`):

| | `micro-6` |
| --- | --: |
| Held chord, average: median program | 37 % |
| Held chord, average: heaviest program | 56 % |
| Worst single block | 65 % |
| Programs with a block over 75 % | 0 |
| Missed deadlines | 0 |

At start-up, with one program loaded, 13 % of the stack was still free, under
the 25 % target. It has not been measured across programs or under live MIDI
stress.

## Build

```sh
cd hardware/daisy
make micro-6
make bench-dsp-micro-6
make bench-factory-banks-micro-6
```

Feature set:
`fast-math,wide-3,voice-block-3,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog-fast,reverb-fdn4,screen`.
MIDI protocol, program storage, USB audio capture, and physical I/O are shared
with the [Micro 4](micro-4.md).
