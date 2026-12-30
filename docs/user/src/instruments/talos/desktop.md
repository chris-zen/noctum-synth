# Talos on the Desktop

Choose Talos at the left end of the top bar. What the app has for every instrument is
in [The Desktop App](../../apps/desktop.md). Talos has no analysis views of its own.

## Sound

| Module | Has |
| --- | --- |
| Sequencer bar | BPM, Play and Record, and the pattern |
| Voices | A pad for each voice, with its level, pan, sends to the delay and the reverb, and mute |
| Voice N | The drum of the selected voice: its model and a list of factory sounds for it at the top right, its knobs, choke group and MIDI note |
| Kit | Drive of all drums together, Coupling, and the level |
| Delay, Reverb | What the voices send to. The delay follows the tempo unless **Sync** is Off |

- **A pad** plays its voice and selects it. Press higher on it for a harder hit.
- **Keys** in the top bar makes `A S D F G H J K` play voices 1 to 8, and `C`/`V` set how
  hard.
- **Space** plays and stops the pattern.

Double-click a knob to reset it to what its model starts with, or click its value and
type it, with a unit where it has one: `250 ms`, `2 s`, `3 kHz`.

## Sequencer

The [pattern editor](../../features/sequencer.md#desktop-editor) shows drums:

- Each row plays a voice, and has its name. A new pattern has a row for each of the
  eight. **+** adds another for the same drum, for instance with other steps or another
  rate, or a parameter row.
- A step has no length, and the pattern no scale: drums end by themselves. Pitch is in
  semitones from the voice's Tune. **Slide** moves a modal drum that still rings, without
  a new blow.
- **Record** writes what you play, on the pads, the computer keyboard or MIDI, into the
  row of the voice.
- A parameter row can move almost any knob of a voice or of the kit, but no choices such
  as the model.

## Settings

**MIDI Patterns** sets when a pattern starts that a [MIDI note](midi.md) selects: at the
end of the loop, or at once. **Reset MIDI map** gives CC 70 to 77 back to the levels of
the voices, after **MIDI Learn** in the right-click menu of a knob gave a controller to
another.
