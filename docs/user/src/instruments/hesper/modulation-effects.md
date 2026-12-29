# Modulation and Effects

Modulation turns a static patch into a responsive instrument. A route takes one
source, applies an amount, and sends it to one destination. Sources include
performance gestures, envelopes, LFOs, parameter rows of the pattern, note number,
velocity, and a constant (DC). The Rev2 Noise and Audio Out sources can be
selected but are not implemented: they always produce zero.

```mermaid
flowchart LR
    Perf["Performance controls"]
    Env["Filter, amp, and aux envelopes"]
    LFO["LFO 1-4"]
    Other["Velocity, key, sequencer, DC"]
    Routes["Modulation routes"]
    Dest["Pitch, tone, level, pan, effects"]

    Perf --> Routes
    Env --> Routes
    LFO --> Routes
    Other --> Routes
    Routes --> Dest
```

## Routes and destinations

There are eight free routes. Each one chooses its source, destination, amount,
and enabled state. Five additional routes are dedicated to common performance
sources: mod wheel, pressure, breath, velocity, and MIDI footswitch. Dedicated
routes let you choose the destination and amount without first choosing a
source.

Routes can control oscillator pitch, shape, level, mix, sub level, noise,
slop, filter cutoff and resonance, audio modulation, amplifier level, pan, LFO
rate and depth, envelope stages and amounts, other route amounts, and effect
controls.

Good starting patches include a slow LFO to cutoff for motion, velocity to
filter envelope amount for expressive playing, or the auxiliary envelope to
oscillator pitch for a short sweep. Use small amounts first: several subtle
routes usually produce more useful motion than one extreme route.

## Pitch modulation: LFO destination vs mod matrix

When you modulate oscillator frequency, the synth does **not** treat every
path the same way. That matches Prophet Rev2 behavior measured on the
[Sequential forum](https://forum.sequential.com/index.php?topic=3203.0).

There are two musical scales:

1. **LFO Amount → Osc Freq** (the LFO’s own destination knob). A little amount
   goes a short distance; amount **96** is one octave of vibrato or sweep at
   full LFO swing.
2. **Mod matrix / Env 3 / aux envelope → Osc Freq**. The same numeric
   “amount” moves pitch farther. Amount **24** is one octave; full amount is
   roughly five octaves either side. Use small values for vibrato-like
   motion.

Rule of thumb: **LFO Amount 4 ≈ matrix Amount 1** when both target oscillator
frequency.

| What you turn | Amount for 1 semitone | Amount for 1 octave |
| --- | ---: | ---: |
| LFO Amount (LFO dest = Osc Freq) | 8 | 96 |
| Mod matrix or Env 3 / aux → Osc Freq | 2 | 24 |

**Why this matters when patching**

- A dedicated LFO to Osc Freq is the gentle path: good for vibrato and slow
  pitch motion without huge detuning.
- Routing an LFO *through* the matrix (source = LFO, dest = Osc Freq) uses the
  **matrix** scale, not the LFO-destination scale. The LFO Amount still
  scales the waveform; the matrix Amount sets how far that waveform can push
  pitch.
- Env 3 / the auxiliary envelope to Osc Freq uses the matrix scale. Full
  positive amount is a very large pitch jump; for a one-octave blip, use
  about **24**.
- Note Number to Osc Freq also uses the matrix scale. Stacked matrix amounts
  totaling **256** match the Osc Key Tracking switch; Note Number
  to Cutoff totaling **128** matches Filter Key Amount **64**.

Steps of a Rev2's gated sequence to Osc Freq stay at **half a semitone per raw step**,
independent of those amount tables.

Related filter calibration (cutoff ticks, key tracking, audio mod) is
summarized in [Rev2 control calibrations](../../../developers/instruments/hesper/calibrations.html).

## Effects

Effects process a layer's stereo voice mix, after polyphony and panning. Each
layer has one effect, with enable, type, mix, clock sync, and two
effect-specific parameters.

| Effect | Character |
| --- | --- |
| Delay Mono | A centered echo made from the summed stereo input. |
| DDL Stereo | Stereo digital delay whose feedback saturates, so repeats distort. A new delay time crossfades in without a pitch change. |
| BBD | Darker, smoothed delay character. A new delay time glides in and bends the repeats' pitch, so an LFO on the time sweeps it like an analogue delay. |
| Chorus | Stereo pitch and time movement. Faster rates get a shallower sweep, so the pitch swing stays within about half a semitone. |
| Phaser High / Low / Mst | Three phaser characters. |
| Flanger 1 / 2 | Two flanger variants. |
| Reverb | Compact multi-delay ambience: parallel combs, then true all-pass diffusers. |
| Ring Mod | Metallic ring modulation, with optional low-note tracking. |
| Distortion | Antialiased soft clipping with tone filtering. |
| HP Filter | Stereo high-pass post-processing. |

Effect Mix blends dry and processed signal. No algorithm's processed signal
contains the dry sound, so the phasers and flangers, which make their notches
by interfering with it, are deepest at a mix of about 0.5. The crossfade has
equal power: dry and processed follow a quarter circle, both at 0.71 halfway,
so the level holds up where both are heard. Distortion and HP Filter cross
linearly instead, because their processed signal stays in step with the dry
one. Mix and both effect parameters move smoothly (5 ms), and turning the
effect on or off or changing its type fades the processed signal out and in
over 10 ms, so none of them click. Every filter, tone and sweep setting is
defined in hertz, so an effect sounds the same at the Daisy's 24 kHz DSP rate
as on the desktop at 48 kHz. The two generic effect parameters have a
different meaning for each algorithm. Delay-style effects can use clock sync;
a synced time longer than one second (slow tempos, long divisions) is halved
until it fits the delay memory, which keeps it on the beat grid. Other
algorithms interpret their two parameters directly. Modulation routes can also
move effect mix and both effect parameters.