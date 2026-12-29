# Selkie MIDI

| Message | Does |
| --- | --- |
| Note on and off | Plays |
| CC 70 to 73 | Exciter Colour, Shape, Contour, Level |
| CC 74 to 77 | Resonator Structure, Brightness, Damping, Level |
| CC 78, 79 | Glide, Damper |
| CC 68 | Legato |
| CC 1 | Mod wheel |
| Channel and polyphonic aftertouch | Aftertouch |
| Pitch bend | Two semitones either way |
| CC 64 | Sustain pedal |
| CC 7 | Master volume |
| CC 123, 120 | All notes off; all sound off, cutting echoes and reverb |
| CC 121 | Resets pedal, wheels and aftertouch |
| Bank Select and Program Change | Load a stored patch on the Mini and the Micro |
| Timing clock, Start, Stop, Continue | Tempo and sequencer, see [MIDI and Clock](../../features/midi.md) |

## Driving a Selkie Micro from the app

With a Selkie Micro on Selkie's MIDI output, the app sends it the notes of the
computer keyboard and the MCP tools, CC 70 to 79, CC 68 and CC 7 as you change
them, Timing Clock while MIDI Clock is Master, and what an input with **Forward**
plays. Other parameters have no controller, so the hardware keeps its own values
for them, and only the first layer is sent.
