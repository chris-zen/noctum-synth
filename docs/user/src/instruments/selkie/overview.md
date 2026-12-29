# Selkie

Selkie (a working name) is a mono synth of two halves. An **exciter** sets
something in motion, and a **resonator** resonates it. Each half has an engine to
choose and the same few knobs, so any exciter can drive any resonator.

```mermaid
flowchart LR
    E[Exciter] --> B[Resonator] --> A[Amp] --> D[Delay] --> R[Reverb]
```

It runs in the [desktop app](../../apps/selkie.md). On a Daisy
Seed it can be [tried with a debug probe](../../../developers/platforms/daisy.html#selkie): it
plays from USB MIDI and has its own pages on the Micro's screen and encoders. It
can store your patches, but does so only if it is built to.

## Exciter

| Engine | What it is |
| --- | --- |
| Saw | A saw that can turn into a triangle |
| Noise | From sparse dust to white noise |
| Mallet | A blow, soft or hard, that can bounce and roll |
| FM | Two sine operators |
| Wavetable | Three banks of eight waves, one morphing into the next |
| Additive | Sine partials, harmonic or stretched like a bell's |

Its knobs are **Colour** (how bright), **Shape** (the engine's own character),
**Contour** (from a short burst to a sound that lasts while the key is held) and
**Level** (how hard it drives the resonator).

## Resonator

| Engine | What it is |
| --- | --- |
| Dry | No resonator: the exciter alone |
| String | A string, flexible to stiff |
| Modal | A string, bar, drum skin or plate |
| Filter | Two resonant filters |
| Comb | Two delays in unison or apart by an interval |
| Tube | A wind instrument's bore; with noise it is blown |

Its knobs are **Structure** (the object's shape), **Brightness** (how strongly
and long the high partials ring), **Damping** (from a long ring to a muted one)
and **Level**.

## Settings of each engine

Each engine also has one or two settings that no other has. They start where they
change nothing.

| Exciter | Settings |
| --- | --- |
| Saw | **Scrape** (bow noise), **Width** (to a square and a narrow pulse) |
| Noise | **Density** (from single drops to a wash) |
| Mallet | **Weight** (light and quick to heavy and slow) |
| FM | **Fine** (detunes the modulator), **Feedback** (fills up the spectrum) |
| Wavetable | **Bank** (Mixed, Sweep, Sparse), **Detune** (a second copy) |
| Additive | **Partials** (how many), **Odd/Even** (their balance) |

| Resonator | Settings |
| --- | --- |
| String, Modal | **Strike** and **Pickup** (where it is hit and where it is heard) |
| Filter | **Mode** (Low, Band, High), **Drive** |
| Comb | **Polarity** (Negative is hollow), **Tuning** (of the second delay) |
| Tube | **Breath** (air in the tone), **Reed** (soft and reedy to stiff and pure) |

## Playing

The last key pressed sounds. There are Glide, Legato, a Damper for released
keys, pitch bend of two semitones and the sustain pedal. Velocity makes a key
louder and brighter.

## Modulation, arpeggiator, sequencer and effects

One LFO, one envelope, velocity, the mod wheel and aftertouch go through eight
routes to the six engine knobs, the pitch and the level. The arpeggiator has the
[Prophet Rev2](../hesper/overview.md)'s modes, but Relatch differs: with
Hold or the pedal, a new chord replaces the held notes. A delay and a reverb follow the voice; each is off while its mix is zero.

The sequencer has the Rev2's patterns. Their rows play notes and move the ten
knobs, the LFO's rate, the amounts of the routes and the mixes of the effects.

The arpeggiator, the sequencer, the LFO and the delay can run at one tempo, the patch's or that
of a MIDI clock. A clock division sets the step of the arpeggiator, and a synced
LFO's length counts in those steps, as on the Rev2.

## Factory patches

22 patches come with it, in the folders Bass, Lead, Wind, Keys, Pluck, Mallet,
Pad and Arp.

The exact ranges, the engines and the patch format, which is frozen at version 1
(2 with patterns),
are in the [`noctum-selkie` README](../../../../../noctum-selkie/README.md).
