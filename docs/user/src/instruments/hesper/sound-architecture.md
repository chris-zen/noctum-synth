# Sound Architecture

Every voice follows the same subtractive signal path. The oscillators and noise
make a harmonically rich source; the filter removes or emphasizes harmonics;
the amplifier envelope shapes the note over time; and pan spread places voices
in the stereo field. Each layer's effect is applied only after that layer's
active voices have been mixed.

```mermaid
flowchart LR
    Keys["Keys and performance controls"]
    Osc["Oscillator 1 + Oscillator 2"]
    Sub["Sub oscillator"]
    Noise["White noise"]
    Mix["Source mix"]
    Filter["Resonant low-pass filter"]
    VCA["Amplifier envelope"]
    Pan["Stereo pan spread"]
    FX["Layer effect"]
    Out["Stereo output"]

    Keys --> Osc
    Osc --> Mix
    Sub --> Mix
    Noise --> Mix
    Mix --> Filter
    Filter --> VCA
    VCA --> Pan
    Pan --> FX
    FX --> Out
```

## Tone sources

Each voice has two main oscillators. Both can use saw, saw/triangle morph,
triangle, or pulse shapes. Tune them together for a focused sound, offset them
slightly for width and movement, or use oscillator 1 as the slave in a hard-sync
lead, with oscillator 2 resetting it. Shape changes the character of the selected waveform.

The sub oscillator adds low-frequency weight. White noise can add breath,
percussion, or texture. Oscillator mix balances the two primary oscillators;
the sub and noise levels are independent additions.

Glide moves each pitched oscillator from the previously played note to its new
target. Fixed Rate uses a constant pitch rate, so wider intervals take longer;
Fixed Time gives every interval the same duration. The Auto variants apply the
same behavior only to overlapping, legato key presses. Note reset controls
whether a new note begins at a repeatable oscillator phase. Keyboard tracking
keeps pitch following the played key, while slop introduces subtle analog-style
drift.

The hardware guides do not publish the timing curve. This implementation maps
values 1–127 logarithmically from approximately 1 ms to 16 seconds; value 0
bypasses Glide. The curve is isolated so measured Rev2 timings can replace it
without changing patches.

## Filter and amplifier

The ladder low-pass filter offers a gentler 2-pole slope and a steeper 4-pole
slope. Cutoff sets brightness; resonance emphasizes frequencies around the
cutoff and can become self-oscillating at high settings. Keyboard tracking
opens the filter on higher notes. Cutoff modulation is additive in semitones:
filter envelope amount opens or closes the filter by 1.25 semitones per unit at
envelope peak (±158.75 at ±127), audio mod spans one octave at full depth, and
mod-matrix / LFO routes to cutoff move it by one semitone per unit (±127).

The amplifier envelope determines a note's volume contour. Pan spread assigns
new voices alternately to each side, so a chord can occupy a wider stereo image
without duplicating the signal.

## Polyphony

Hesper has up to 16 voices. For a player, a voice is simply one independently
articulated note. The desktop and the Mini have 16; the Micro has fewer.

## Playing behavior

A new key takes an idle voice, then a released one. If every voice is held, the
oldest is replaced. The same note again retriggers its voice.

Velocity shapes loudness and filter when those amounts are above zero. Pitch
bend, mod wheel, pressure, breath, foot controller and expression can each be
modulation sources, and the sustain pedal holds released notes.
