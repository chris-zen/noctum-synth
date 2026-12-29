# Micro 4

**Instrument:** [Prophet Rev2](../instruments/hesper/overview.md) · **Platform:** [Daisy Seed 1.1](../../developers/platforms/daisy.html) · **Voices:** 4

A shipping model, alongside [Micro 1](micro-1.md). A four-voice polyphonic virtual-analog synthesizer
built on the Daisy Seed 1.1 (STM32H750 Cortex-M7 at 480 MHz).

## Audio

Output runs at **48 kHz**. The internal sound engine operates at **24 kHz** and
is reconstructed to the output rate through a half-band interpolator. This keeps
four voices within the Cortex-M7's DSP budget while retaining full MIDI and
patch compatibility.

A USB Audio Class 1 capture interface mirrors the post-effects stereo output as
packed 24-bit PCM at 48 kHz when a host opens the stream. The analog DAC is
always active.

## Voices and polyphony

Four independently articulated notes. Voice allocation follows a standard
last-note priority scheme: released voices are reused before held voices are
stolen. Playing the same note again retriggers its existing voice rather than
stacking a duplicate. Unison stacks a layer's voices onto a single pitch with
detune spread.

Stack and Split programs play as two layers of **two voices each**, with an
effect per layer. Normal programs get all four voices. Program recall selects
Layer A for editing and Rev2 edit-layer NRPN 4190 selects Layer B.

The four voices are computed as two voice blocks of two, each in a 2-lane
register.

## Low-pass filter

**Analog OTA Lite** — a four-stage OTA cascade with a saturating resonance
loop, fitted to a Novation Peak. Switchable between 2-pole (gentler) and 4-pole
(steeper) slopes. Self-oscillating at the top of the resonance range. Supports
keyboard tracking, envelope amount, velocity sensitivity, and audio-rate
modulation from oscillator 1.

It is the desktop's Analog OTA Cascade cut down to one division a sample for
the STM32H750, and runs without oversampling. The desktop application offers
the other filter models for auditioning; the Micro 4 firmware compiles only
Analog OTA Lite (`filter-ota-lite`).

## Build

```sh
cd hardware/daisy
make micro-4
make bench-dsp-micro-4
make bench-factory-banks-micro-4
```

Feature set:
`fast-math,wide-2,voice-block-2,voice-packs-2,layers-2,downsampling,filter-ota-lite,engine-analog,reverb-fdn8,screen`.
See the [Daisy Seed](../../developers/platforms/daisy.html) guide for the full flag list.

## MIDI and program storage

USB MIDI in both directions on all channels. Supports the full Prophet Rev2
CC, NRPN, and SysEx protocol described in the [MIDI Spec](../instruments/hesper/midi-spec.md).

Programs are stored in the Daisy's 8 MiB QSPI flash: **8 banks × 128 programs**
(1,024 total slots) with persistent read-modify-write storage. Bank Select
(CC0/CC32) followed by Program Change recalls a program. Rev2 and Prophet '08
Program Data SysEx messages save patches to their addressed slot. The last
loaded program is restored on power-up.

Every slot preserves both layers, their names and supported parameters,
Normal/Stack/Split mode, and split point.

MIDI clock modes: Off (patch BPM), Slave (follow external Timing Clock), and
Slave No S/S (follow clock, ignore Start/Stop). Continue, Master, and Slave Thru
are not implemented on this model.

## Physical I/O

| Connection | Purpose |
| --- | --- |
| USB (micro-B) | MIDI, UAC1 audio capture, firmware updates (DFU) |
| 3.5 mm TRS | Stereo line output (WM8731 codec) |
| Debug header | probe-rs flashing and RTT logging |

An onboard user LED indicates MIDI activity (dim pulse) and audio overruns
(bright triple flash).

## Compatibility

Complete programs are interchangeable with the desktop application and all
other Noctum models. The Micro 4 uses the same `noctum-hesper` program model and
Rev2/P08 codecs.
