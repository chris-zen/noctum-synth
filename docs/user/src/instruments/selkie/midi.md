# Selkie MIDI

| Message | Does |
| --- | --- |
| Note on and off | Plays |
| CC 70 to 73 | Exciter Colour, Shape, Contour, Level |
| CC 74 to 77 | Resonator Structure, Brightness, Damping, Level |
| CC 78, 79 | Glide, Damper |
| CC 80 to 87 | Amount of modulation slots 1 to 8 |
| CC 12, 13 | Exciter and resonator |
| CC 14, 15 | LFO rate and wave |
| CC 16 to 19 | Envelope attack, decay, sustain, release |
| CC 20 to 23 | Delay mix, time, feedback, tone |
| CC 24 to 26 | Reverb mix, decay, tone |
| CC 68 | Legato |
| NRPN | Any parameter, see [below](#nrpn) |
| CC 1 | Mod wheel |
| Channel and polyphonic aftertouch | Aftertouch |
| Pitch bend | Two semitones either way |
| CC 64 | Sustain pedal |
| CC 7 | Master volume |
| CC 123, 120 | All notes off; all sound off, cutting echoes and reverb |
| CC 121 | Resets pedal, wheels and aftertouch |
| Bank Select and Program Change | Load a stored patch on the Mini and the Micro |
| Timing clock, Start, Stop, Continue | Tempo and sequencer, see [MIDI and Clock](../../features/midi.md) |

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
A timbre with a MIDI channel of its own is also reached on it, with the numbers of
the first timbre, on the desktop.

## Sending changes

**Send changes as** in Settings says how a knob that you turn in the app is
sent: **Off**, **CC** (the default, with NRPN for a parameter that has no
controller) or **NRPN**. A timbre after the first is always sent as
NRPN, because a controller names none. On the Mini, **Send Changes** on the MIDI
page of the settings does the same for the front panel.

## Driving a Selkie Micro from the app

With a Selkie Micro on Selkie's MIDI output, the app sends it the notes of the
computer keyboard and the MCP tools, your changes as set above, CC 7, Timing
Clock while MIDI Clock is Master, and what an input with **Forward** plays. On
connecting, or loading a patch, it sends CC 70 to 79 and CC 68 of the first layer
only. The Micro takes controllers, not NRPN.
