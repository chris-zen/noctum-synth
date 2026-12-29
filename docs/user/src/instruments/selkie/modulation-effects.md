# Modulation and Effects

## Routes

Eight routes each have a source, a destination and an amount from -1 to 1.

| Source | What it gives |
| --- | --- |
| LFO, LFO 2 | 0.05 to 30 Hz, or a length at the tempo. Triangle and Random swing both ways; Saw, Reverse Saw and Square go from 0 upwards. Retrigger starts it anew on every note |
| Envelope, Envelope 2 | Its own attack, decay, sustain and release, started by every note that is not legato |
| Velocity | How hard the key was played |
| Mod Wheel | CC 1 |
| Aftertouch | Channel aftertouch; polyphonic aftertouch counts the same |

| Destination | What an amount does |
| --- | --- |
| Colour, Shape, Contour, Structure, Brightness, Damping | Adds to the knob. Routes add up |
| Pitch | 0.2 is a vibrato, 0.35 about a semitone, 0.79 an octave |
| Level | Above 0 the source opens the level, as a swell; below 0 it takes it down |

The wheel cannot scale the depth of an LFO: a route has one source.

## Playing response

| Control | What it does |
| --- | --- |
| Velocity | A harder key is louder and brighter |
| Glide | Up to 2 seconds from key to key |
| Legato | A key pressed while another is held moves the pitch without a new strike |
| Damper | How long a released note rings |
| Play mode | **Mono**: one note. **Poly**: a voice for each key |
| Unison, Detune, Spread | Several voices on each note, detuned and spread from left to right |

Pitch bend covers two semitones either way, and the sustain pedal holds notes.

## Effects

The delay comes first, then the reverb. Each is off while its **Mix** is 0.

| Effect | Controls |
| --- | --- |
| Delay | **Time** (20 ms to 2 s, or a note value with Sync), **Feedback**, **Tone** (each repeat darker) |
| Reverb | **Decay** (0.3 to 10 s), **Tone** |

The [arpeggiator](../../features/arpeggiator.md) and the
[sequencer](../../features/sequencer.md) share a tempo with a synced LFO and delay.
