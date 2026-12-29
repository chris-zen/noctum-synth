# Arpeggiator

Both instruments have the same arpeggiator. It plays the held keys one after the
other, a step of the [clock](midi.md#clock) each.

| Control | What it does |
| --- | --- |
| On | Takes over the held keys |
| Mode | Up, Down, Up-Down, Random, or Assign (the order you pressed them) |
| Range | One to three octaves |
| Repeats | Plays each note more than once |
| Hold | Keeps playing after the keys are up, as the sustain pedal does |
| Relatch | See below |

**Relatch** differs between the instruments. On Hesper, as on a Rev2, it replaces
the held keys when you play a new chord and does nothing with Hold on. On Selkie
it makes a new chord replace the notes that Hold or the pedal keeps.

A running [pattern](sequencer.md#keys-and-scale) may make the arpeggiator wait,
depending on what starts it.

Find it on the panel's ARP tab and, on the desktop, in the Arpeggiator module.
