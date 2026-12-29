# Noctum

> This guide is being rewritten; parts of it may be out of date.

Noctum is a platform for building virtual-analog synthesizers in Rust. Its first complete instrument is a virtual-analog polysynth inspired by the Sequential Prophet Rev2: a
subtractive instrument with two oscillators per voice, a resonant low-pass
filter, three envelopes, four LFOs, flexible modulation routing, stereo spread,
and an effect per layer. It is an original implementation, not a clone.

Noctum is available in different hardware [models](products/overview.md), each
running the same sound engine and sharing the same patch format and MIDI
protocol. Currently shipping: **Micro 6** (six voices, the default model),
**Micro 4** (four voices) and **Micro 1** (one voice), all on the Daisy Seed 1.1.

## What it sounds like

Two analog-style oscillators per voice — saw, triangle, pulse, and blended
shapes — feed a resonant ladder low-pass filter with switchable 2-pole and
4-pole slopes. Three DADSR envelopes and four LFOs animate pitch, timbre,
levels, and effects. Eight freely assignable modulation routes plus five
dedicated performance routes let you build patches that respond to velocity,
aftertouch, mod wheel, and more.

Stereo output with per-voice pan spread places chords across the field. Per-layer
effects — delay, chorus, flanger, phaser, reverb, ring modulation, distortion,
and high-pass filtering — process each layer's mixed voice output.

16-voice polyphony on the desktop application. Hardware models balance voice
count against CPU budget to keep a consistent sound character.

## How the project is organised

Three things vary independently, and the book follows them:

- **Instruments** are front panels: the parameters, the voice and the modulation
  layout. The [Prophet Rev2](instruments/hesper/overview.md) is the first;
  [Selkie](instruments/selkie/overview.md), a mono synth that so far runs on
  the desktop, is the second.
- **Sound parts** (oscillators, filters, effects) are shared by every
  instrument. They are in the `noctum-core` crate.
- **Platforms** are what it runs on: the [desktop app](apps/desktop.md), the
  Daisy Seed and the Raspberry Pi.

A [product](products/overview.md) is one instrument on one platform with a
voice count: Micro 4 is the Rev2 on a Daisy Seed with four voices. The
[workspace map](../developers/sdk/workspace.html) shows how the crates fit together.

| Section | Who it's for |
| --- | --- |
| [Products](products/overview.md) | Choosing a model, understanding voice and rate trade-offs |
| [Instruments](instruments/hesper/overview.md) | Learning an instrument's sound, parameters and MIDI; embedding its engine in a host |
| [Apps](apps/desktop.md) | Running the desktop app and the AI sound-design tools |
| [Platforms](../developers/platforms/overview.html) | Building, flashing, and debugging firmware |
| [SDK](../developers/sdk/workspace.html) | Where each crate fits, and how to add an instrument |
