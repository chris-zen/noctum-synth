# Talos MIDI

| Message | Does |
| --- | --- |
| Notes 0 to 15 | Select patterns 1 to 16. One that does not exist does nothing |
| Notes 16 to 127 | Hit the voices that have the note |
| CC 70 to 77 | Levels of voices 1 to 8 |
| CC 12 to 19, 20 to 27, 80 to 87 | Tune, decay and color of voices 1 to 8 |
| CC 88 to 91 | Kit drive, delay time, delay feedback, reverb decay |
| NRPN | Any parameter, see [below](#nrpn) |
| CC 7 | Master volume |
| CC 123, 120 | Stop the pattern; 120 also cuts off all sound |
| Bank Select and Program Change | Load a saved program |
| Timing clock, Start, Stop, Continue | Tempo and patterns, see [MIDI and Clock](../../features/midi.md) |

A controller does what the table says until you give it to another knob with
**MIDI Learn**.

Notes only hit drums or select patterns: they never start or transpose a pattern.

A new program has these notes, and **Note** in the module of a voice changes its own.
Voices with the same note play together.

| Voice | 1 Kick | 2 Snare | 3 Clap | 4 Hat | 5 Hat | 6 Skin | 7 Plate | 8 Drops |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Note | 36 | 38 | 39 | 42 | 46 | 41 | 49 | 80 |

## Program numbers

Programs are counted in the order of their names: first the factory ones, from Club
at 0 to Wood and Glass at 7, then yours. A bank has 128. The input needs **Patches** on
in Settings.

## NRPN

Every parameter can be set with an NRPN, at 14 bits:

| Order | Controller | Carries |
| --- | --- | --- |
| 1 | CC 99 | Number, high 7 bits |
| 2 | CC 98 | Number, low 7 bits |
| 3 | CC 6 | Value, high 7 bits |
| 4 | CC 38 | Value, low 7 bits |

A change takes effect with CC 38. CC 96 and 97 step the last value up and down.
A choice, a switch, a note or a tempo is sent as itself: the third choice is 2.
A range from 0 to 1 is sent as 0 to 16383, and one from −1 to 1 with 8192 as 0.
The numbers are in [MIDI Parameters](midi-parameters.md).

## The MIDI output

With hardware on Talos's MIDI output, the app sends it the hits of the pads and the
computer keyboard as notes, CC 7 and your changes. **Send changes as** in Settings says how a knob that you turn in the app is
sent: **Off**, **CC** (the default, with NRPN for a parameter that has no
controller) or **NRPN**. On
connecting, or loading a kit, it sends the levels of the voices. The patterns are
not sent.
