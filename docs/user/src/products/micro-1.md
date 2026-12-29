# Micro 1

**Instrument:** [Prophet Rev2](../instruments/hesper/overview.md) · **Platform:** [Daisy Seed 1.1](../../developers/platforms/daisy.html) · **Voices:** 1

A monophonic variant of the Micro platform built on the same Daisy Seed 1.1.

With one voice, the internal engine runs at the full **48 kHz** rate without
the half-band interpolator used by the Micro 4. Oscillators and the filter
therefore operate at double the Micro 4 internal bandwidth, trading polyphony
for fidelity.

## Low-pass filter

**Analog OTA Lite**, the same filter as on the [Micro 4](micro-4.md): four
stages with a resonance that saturates, switchable between 2-pole (gentler) and
4-pole (steeper), and self-oscillating at the top of the resonance range. It has
keyboard tracking, envelope amount, velocity and audio-rate modulation from
oscillator 1.

## Other characteristics

MIDI protocol, program storage, USB audio capture, and physical I/O are shared
with the [Micro 4](micro-4.md).

It preserves complete two-layer programs while compiling exactly one physical
voice and one effects region. Recall selects Layer A; NRPN 4190
selects B. Stored Stack/Split programs remain intact and report degraded status
because only the selected component is rendered.

## Build

```sh
cd hardware/daisy
make micro-1
make bench-dsp-micro-1
make bench-factory-banks-micro-1
```

Feature set:
`fast-math,wide-1,voice-block-1,voice-packs-1,filter-ota-lite,engine-analog,reverb-fdn8,screen`.
See the [Daisy Seed](../../developers/platforms/daisy.html) guide for the feature flags.
