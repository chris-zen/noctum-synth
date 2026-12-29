# Talos MIDI

| Message | Does |
| --- | --- |
| Notes 0 to 15 | Select patterns 1 to 16. One that does not exist does nothing |
| Notes 16 to 127 | Hit the voices that have the note |
| CC 70 to 77 | Levels of voices 1 to 8, or what you gave these controllers |
| CC 7 | Master volume |
| CC 123, 120 | Stop the pattern; 120 also cuts off all sound |
| Bank Select and Program Change | Load a saved program |
| Timing clock, Start, Stop, Continue | Tempo and patterns, see [MIDI and Clock](../../features/midi.md) |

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

## The MIDI output

With hardware on Talos's MIDI output, the app sends it the hits of the pads and the
computer keyboard as notes, the levels of the voices as CC 70 to 77, and CC 7. The
patterns are not sent.
