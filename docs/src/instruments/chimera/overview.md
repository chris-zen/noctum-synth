# Chimera

Chimera (a working name) is a mono synth of two halves. An **exciter** sets
something in motion, and a **body** resonates it. Each half has an engine to
choose and the same few knobs, so any exciter can drive any body.

```mermaid
flowchart LR
    E[Exciter] --> B[Body] --> A[Amp] --> D[Delay] --> R[Reverb]
```

It runs in the [Chimera app](../../apps/chimera.md). On a Daisy
Seed it can be [tried with a debug probe](../../platforms/daisy.md#chimera): it
plays from USB MIDI, without a screen. It can store your patches, but does so
only if it is built to.

## Exciter

| Engine | What it is |
| --- | --- |
| Saw | A saw that can turn into a triangle |
| Noise | From sparse dust to white noise |
| Mallet | A blow, soft or hard, that can bounce and roll |
| FM | Two sine operators |
| Wavetable | Eight waves, one morphing into the next |
| Additive | Sine partials, harmonic or stretched like a bell's |

Its knobs are **Colour** (how bright), **Shape** (the engine's own character),
**Contour** (from a short burst to a sound that lasts while the key is held) and
**Level** (how hard it drives the body).

## Body

| Engine | What it is |
| --- | --- |
| Dry | No body: the exciter alone |
| String | A string, flexible to stiff |
| Modal | A string, bar, drum skin or plate |
| Filter | Two resonant low-pass filters |
| Comb | Two delays in unison or apart by an interval |
| Tube | A wind instrument's bore; with noise it is blown |

Its knobs are **Structure** (the object's shape), **Brightness** (how strongly
and long the high partials ring), **Damping** (from a long ring to a muted one)
and **Level**.

## Playing

The last key pressed sounds. There are Glide, Legato, a Damper for released
keys, pitch bend of two semitones and the sustain pedal. Velocity makes a key
louder and brighter.

## Modulation, arpeggiator and effects

One LFO, one envelope, velocity, the mod wheel and aftertouch go through eight
routes to the six engine knobs, the pitch and the level. The arpeggiator has the
[Prophet Rev2](../prophet-rev2/overview.md)'s modes and clock divisions, but
Relatch differs: with Hold or the pedal, a new chord replaces the held notes. A
delay and a reverb follow the voice; each is off while its mix is zero. There is
no sequencer.

## Factory patches

22 patches come with it, in the folders Bass, Lead, Wind, Keys, Pluck, Mallet,
Pad and Arp.

The exact ranges, the engines and the patch format, which is frozen at version 1,
are in the [`synth-chimera` README](../../../../synth-chimera/README.md).
