# Rev2 Control Calibrations

Noctum uses these Prophet Rev2–compatible control laws for pitch modulation,
filter tracking, and envelope timing so patches and MIDI decode match hardware
where those laws are established.

## Oscillator frequency modulation

Two amount scales apply when the destination is oscillator frequency.

### LFO Amount → Osc Freq

Use when an LFO’s **own destination** is Osc 1 / Osc 2 / Osc All Freq.

| LFO Amount | Musical span |
| ---: | --- |
| 8 | 1 semitone |
| 96 | 1 octave |

At full Amount (127), peak swing is ≈ 15.875 semitones.

### Mod matrix / Env 3 → Osc Freq

Use for free or dedicated matrix slots and for the auxiliary (Env 3)
envelope destination.

| Matrix / Env amount | Musical span |
| ---: | --- |
| 2 | 1 semitone |
| 24 | 1 octave |

At full amount (±127), span is ±63.5 semitones.

**Cross-check:** LFO Amount **4** matches matrix Amount **1**.

An LFO used as a **matrix** source (source = LFO, dest = Osc Freq) uses the
matrix table. LFO Amount still scales the LFO waveform; matrix Amount sets the
pitch range of that route.

## Filter cutoff and keyboard tracking

| Spec | Value |
| --- | --- |
| Cutoff step | 1 semitone per raw tick |
| 440 Hz reference | raw **93** = 440 Hz |
| Cutoff max | raw **164** |
| Envelope Amount depth | **1.25** semitones per unit (also Envelope Velocity) |
| Key Amount unity | raw **64** = 1:1 keyboard tracking |
| Key Amount 64 + Cutoff 0 at middle C | filter near C1 (−2 octaves) |
| Key Amount 64 + Cutoff 24 | self-osc / cutoff tracks the played note |
| Audio Mod full | ±1 octave cutoff sweep from Osc 1 |

The manuals give no frequency for cutoff values. The 440 Hz row is estimated
from recordings of factory programs on one Rev2, not from a direct reading. The
recordings are the ADL-MusicLab "No talking" videos, which play each program's
stored sequence without external effects
([bank 1](https://www.youtube.com/watch?v=rWwyXz1-YZw),
[bank 4](https://www.youtube.com/watch?v=qX0BQvs0Sqk)):

| Program | Relevant settings | Heard on the Rev2 |
| --- | --- | --- |
| F4-126 Filter Test | self-oscillating, Cutoff 24, Key Amount 64 | notes 60/64/67 sound at about 267/337/400 Hz, the played notes |
| F1-110 Curtis Drum | self-oscillating, oscillators off, Cutoff 41, Key Amount 30 | note 42 settles at 68 Hz, as this scale predicts (raw 105 predicts 47 Hz) |
| F4-120 Space Invaders | self-oscillating, Key Amount 0, swept by the envelope and an LFO | best fit puts 440 Hz at raw 91 |
| F1-105 Brutality Bass | Cutoff 93, Key Amount 0, no envelope | strongest near 450 Hz (it also uses a resonant high-pass effect) |

The envelope depth comes from the same recordings, by rendering the programs in
Noctum at several depths:

| Program | How the envelope shows | Semitones per unit |
| --- | --- | --- |
| F4-128 A/D Test | brightness of plain saws held at the envelope's sustain level | about 1.26 |
| F1-110 Curtis Drum | pitch of the self-oscillating filter as the envelope decays | 1.17–1.35 |
| F4-120 Space Invaders | pitch of the self-oscillating filter over a slow decay | about 1.19 |

LFO, mod-matrix, sequencer and Env 3 routes to the cutoff stay at 1.0 semitone
per unit. Space Invaders suggests about 1.2 for an LFO too, but no other program
has confirmed it.

Keyboard tracking counts from MIDI note 0, as described on the
[Sequential forum](https://forum.sequential.com/index.php?topic=4444.0). With
440 Hz at raw 93, that makes Cutoff 24 with Key Amount 64 follow the played note.

The [PresetPatch Rev2 appendix](https://www.presetpatch.com/articles/prophet-rev2-technical-details---appendix)
lists raw 105 as 440 Hz. That does not fit the recordings, and it would need
tracking to count from note −12.

To check the scale on a Rev2: 4-pole, Resonance 127, oscillators off, Key,
envelope and LFO amounts at 0. Cutoff 93 should self-oscillate near 440 Hz.

## Note names

MIDI note numbers are never shifted: middle C is always 60 (261.6 Hz). Only
the octave label varies: the Rev2 itself numbers octaves two ways, and the
cutoff note names an audio frequency.

| Where | Middle C | Range | Source |
| --- | --- | --- | --- |
| Split point | C3 | C-2…G8 | Rev2 User's Guide, Split Point `C-2...C8` |
| Play control, analysis views, MCP tools | C3 | C-2…G8 | Noctum's own readouts, following the split point |
| Sequencer grid | C5 | C0…G10 | Rev2 User's Guide, polyphonic sequence note `C0 - G10` |
| Cutoff note | C4 | C-1… | Usual convention (440 Hz = A4), matching the Hz shown beside it |
| Osc Freq knob | — | C0…C10 | Panel index of the 0–120 setting, not a MIDI note |

The Rev2 ones come from the manual text. None has been checked against the display of a
Rev2.

## Envelope timing

| Segment | Raw 0 | Raw 127 |
| --- | --- | --- |
| Attack / decay | ≈ 3 ms | ≈ 24.66 s |
| Release | ≈ 3 ms | ≈ 40 s |

Intermediate values interpolate between measured anchors. Delay stays 0–5 s in
Rev2 MIDI mapping. Development harness knobs use the same attack/decay/release
maxima.

## Note Number as a mod source

Note Number starts at MIDI note 0 and counts out of 128: an amount of 128 adds
one raw destination step per key. The figures come from the
[forum appendix](https://forum.sequential.com/index.php?topic=3203.0) and look
calculated rather than measured.

| Goal | Note Num amount |
| --- | ---: |
| Match Osc Key Tracking (on) | 256 to Osc Freq (split across slots) |
| Match Key Amount 64 to cutoff | 128 to Filter Cutoff (split across slots) |

A negative DC offset may be needed so the first physical key starts at a useful
baseline.

## Open calibrations

- Osc Slop depth and free-running animation are not yet at Rev2 scale.
- Hardware velocity and pressure curves reshape the keybed before the engine;
  they do not reshape received MIDI. Host MIDI into Noctum stays linear unless
  an input-curve setting is added.
