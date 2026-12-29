# Selkie in the App

[Selkie](../instruments/selkie/overview.md) is the second instrument of the
[desktop application](desktop.md). Choose it at the left end of the top bar. What the
app has for every instrument, such as the bars, the patch browser, the history, the
devices and the computer keyboard, works as described there; this page is about the rest.

Selkie has no analysis views of its own yet. The [MCP tools](mcp.md)
work on it while it is selected; [Instruments](mcp.md#instruments) says which of them it
refuses.

## Sound

The page goes the way the sound does, and everything is always on it.

The [Sequencer bar](#sequencer) is at the top, with the tempo that the arpeggiator, the
patterns, a synced LFO and a synced delay
[share](../../../../noctum-selkie/README.md#clock). **Arp Div** is a step of the
arpeggiator and what the length of the LFO counts in. While **MIDI Clock** in Settings
is Slave and a clock comes in, the BPM shows its tempo and cannot be changed.

| Exciter | Resonator |
| --- | --- |
| Engine: Saw, Noise, Mallet, FM, Wavetable, Additive | Engine: Dry, String, Modal, Filter, Comb, Tube |
| Colour, Shape, Contour, Level | Structure, Brightness, Damping, Level |

Choose the engine at the top right of its module. Under the four knobs are the
[settings that only that engine has](../../../../noctum-selkie/README.md#settings-of-each-engine);
the rest of the page does not move when they change.

| Module | Has |
| --- | --- |
| LFO | Shape, Freq, Clk Sync, Key Sync. With Clk Sync, Freq steps through lengths, and the page says what they come to |
| Envelope | Attack, Decay, Sustain, Release |
| Modulation Matrix | The eight [routes](../../../../noctum-selkie/README.md#modulation): source, destination, amount. The number of a route in use is filled |
| Arpeggiator | On, Range, mode, Hold, Repeats, Relatch: see [Arpeggiator](../../../../noctum-selkie/README.md#arpeggiator) |
| Effects | The [delay and the reverb](../../../../noctum-selkie/README.md#effects); each is off while its Mix is 0. A synced delay has no use for Time |
| Play | Glide, Damper and Legato: see [Playing](../../../../noctum-selkie/README.md#playing) |

Double-click a knob to reset it, or click its value and type: times, pitches and rates
are read with their units (`250 ms`, `2 s`, `5 Hz`, `3 kHz`). FM Fine and Comb Tuning
are in semitones (`st`) and Wavetable Detune in cents; for the first two, `ct` after a
number means cents.

## Layers

The **Layers** bar above the page sets 1, 2 or 4 layers. Each layer is a whole sound with
its patterns, arpeggiator, delay and reverb, and the 16 voices are shared equally: 16, 8 or
4 each. With more than one, a row for each gives the keys that play it, its MIDI channel
(or all), level, pan and transpose. Layers with the same keys stack, different key ranges
split the keyboard, and different channels make each a part of its own.

Click **Layer N** to edit it: the Sound and Sequencer pages, and the controllers on the
MIDI inputs, then act on that layer. **Sound…** gives it the sound and patterns of a saved
patch (its first layer). A new layer starts from the init patch, and going down to fewer
drops the last ones; undo brings them back. Tempo, the pedal and the wheels are shared, and
Play runs the patterns of all layers. Changing the number stops what sounds.

A saved patch holds all layers and their zones. Versions of the app from before this do not
open a patch with several layers or a changed zone. A Selkie on the MIDI output is sent
the first layer only.

## Sequencer

A patch has patterns, written and recorded with the same
[editor](../instruments/hesper/sequencers.md#desktop-editor) as the Rev2's. The
Sequencer view and the bar at the top of Sound play the same ones, and Space plays and stops.
What is Selkie's own:

- Each [layer](#layers) has patterns of its own. In Mono, of the notes that start together,
  one sounds; in Poly they sound as a chord.
- A row of values moves one of the ten knobs of the table below, the rate of the LFO, the
  amount of a route, or the mix of the delay or the reverb. It
  adds to where the knob stands, and the knob on the page does not move.
- Patterns are saved with the patch and are part of its history. A patch without any is
  the same file as before; a version of the app from before the sequencer does not open one
  that has them.
- A Selkie on the MIDI output has no sequencer, and is sent nothing that a pattern plays.

## MIDI

Selkie hears the inputs of the app, on the channels chosen there.

| Message | Does |
| --- | --- |
| Note on and off | Plays; the last key sounds |
| CC 70 to 73 | Exciter Colour, Shape, Contour, Level |
| CC 74 to 77 | Resonator Structure, Brightness, Damping, Level |
| CC 78, 79 | Glide, Damper |
| CC 68 | Legato |
| CC 1 | Mod wheel, a modulation source |
| Channel and polyphonic aftertouch | Aftertouch, a modulation source |
| Pitch bend | Two semitones either way |
| CC 64 | Sustain pedal |
| CC 7 | Master volume, unless the source is **Off** or **Ext** |
| CC 123 | All notes off |
| CC 120 | All sound off: all notes off, with the echoes and the reverb cut at once |
| CC 121 | Lifts the pedal, centres the pitch wheel, lowers the mod wheel and lets go of the aftertouch |
| Timing clock | Sets the tempo, from the clock source of the app. Start and Continue play the pattern and Stop stops it, unless **MIDI Clock** is Slave No S/S |

To give a knob another controller, right-click it, choose **MIDI Learn** and turn a
knob of the controller. The menu also shows the controller the knob has, to **Forget**
it, and has **Reset**. Every knob can learn one, and so can a setting of an engine shown
as buttons; only the ten knobs of the table have one at the start. A setting then answers
to its controller whatever engine is chosen. CC 1, 7, 64, 68 and 120 to 127 have fixed
meanings, and CC 0 and 32 select banks: none of them can be learnt. A knob that leaves the
page before a controller moves, or that you leave the page of, stops waiting. **Reset MIDI
map**, at the bottom of Settings, restores the table above. The controllers are not part
of a patch.

### Hardware on the MIDI output

A Selkie Micro on the MIDI output follows the app. Selkie has an output of its own in
Settings, with its channel and its [Own Input](desktop.md#settings), which is open while
Selkie is selected. It gets:

- the notes of the computer keyboard and of the [MCP tools](mcp.md);
- CC 70 to 79 for the ten knobs of the table, CC 68 for Legato and CC 7 for the master
  volume, whenever the app changes one: on the panel, with a tool, with undo, or by
  loading a patch. A patch that you browse is sent once you stay on it;
- all of these once when it connects;
- Timing Clock at the BPM of the patch, while **MIDI Clock** is Master;
- notes off and CC 120 with **Stop All**;
- what an input with **Forward** plays, Bank Select and Program Change included. Of SysEx
  only Selkie's own goes on, by which the hardware stores the sound it has in a slot.

The other parameters have no controller, so the hardware keeps its own values for them,
and the app cannot send it a whole patch. The controllers are always those
of the table above, also when a knob here has learnt another one: a forwarded controller
arrives as it is, and turns there what the table says. What an input plays without Forward,
and what it changes on the panel, is not sent.

When an input goes away, all that is held is let go. **Stop All** does the same and,
as CC 120 does, cuts off what still sounds.

## Files

Selkie's files are in a `selkie/` folder inside the
[config folder](desktop.md#where-files-are-kept). The factory patches are in the
`Factory` folder of its library, which is read-only unless **Edit factory patches** is ticked in
**Settings** > **General**. Each is written once: one that you change, rename or remove is not
written again. To get it back as it came, remove its file and its line in `installed` of
`library.json`.

Selkie was an app of its own for a while. Its last sound is copied from there at the
first start. Its settings are not: inputs, clock, volume and the MCP server are those of
this app, which were the Rev2's. An MCP client that was connected to port 7412 has to use
the [address of this app](mcp.md#connecting-a-client) instead. What such a build finds in its files is as it left
it, except that the patch browser and the controllers follow what is changed here.
