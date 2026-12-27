# Chimera in the App

[Chimera](../instruments/chimera/overview.md) is the second instrument of the
[desktop application](desktop.md). Choose it at the left end of the top bar. What the
app has for every instrument, such as the bars, the patch browser, the history, the
devices and the computer keyboard, works as described there; this page is about the rest.

Chimera has no sequencer and no analysis views of its own yet. The [MCP tools](mcp.md)
work on it while it is selected; [Instruments](mcp.md#instruments) says which of them it
refuses.

## Panel

| Exciter | Resonator |
| --- | --- |
| Engine: Saw, Noise, Mallet, FM, Wavetable, Additive | Engine: Dry, String, Modal, Filter, Comb, Tube |
| Colour, Shape, Contour, Level | Structure, Brightness, Damping, Level |

Under them, **Play** has Glide, Damper and Legato: see
[Playing](../../../synth-chimera/README.md#playing).

**More** unfolds the settings that only the chosen engines have, under their
columns: see [Settings of each engine](../../../synth-chimera/README.md#settings-of-each-engine).
FM Fine and Comb Tuning are shown in semitones (`st`) and Wavetable Detune in
cents, and can be typed so; for the first two, `ct` after a number means cents.

**Clock** is what the arpeggiator, a synced LFO and a synced delay
[share](../../../synth-chimera/README.md#clock): the BPM, and the Division, which is a
step of the arpeggiator and what the length of the LFO counts in. While **MIDI Clock**
in Settings is Slave and a clock comes in, the BPM shows its tempo and cannot be changed.

**Arp** turns the [arpeggiator](../../../synth-chimera/README.md#arpeggiator) on, and
**Arpeggiator** unfolds its mode, range, repeats, Hold and Relatch. **Effects** unfolds
the [delay and the reverb](../../../synth-chimera/README.md#effects); each is off while
its Mix is 0.

**Modulation** unfolds the LFO (Rate, wave, Retrigger, and Clock Sync with its
Length in steps, which then replaces the Rate), the envelope and the eight routes: see
[Modulation](../../../synth-chimera/README.md#modulation). Rates and times are shown in
Hz, ms and s and can be typed. Double-click an amount to zero it.

Double-click a knob to reset it, or type into its value.

## MIDI

Chimera hears the inputs of the app, on the channels chosen there.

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
| Timing clock | Sets the tempo, from the clock source of the app. Start, Stop and Continue do nothing |

To give a knob another controller, click the CC number under it, then turn a
knob of the controller. The settings under **More** have none (`no CC`)
until they are given one so; it then turns that setting whatever engine is chosen. A
setting that goes out of view before a controller moves stops waiting for it. **Reset MIDI
map**, at the bottom of Settings, restores the table above. The controllers are not
part of a patch.

### Hardware on the MIDI output

A Chimera Micro on the MIDI output follows the app. Chimera has an output of its own in
Settings, with its channel and its [Own Input](desktop.md#settings), which is open while
Chimera is selected. It gets:

- the notes of the computer keyboard and of the [MCP tools](mcp.md);
- CC 70 to 79 for the ten knobs of the table, CC 68 for Legato and CC 7 for the master
  volume, whenever the app changes one: on the panel, with a tool, with undo, or by
  loading a patch. A patch that you browse is sent once you stay on it;
- all of these once when it connects;
- Timing Clock at the BPM of the patch, while **MIDI Clock** is Master;
- notes off and CC 120 with **Stop All**;
- what an input with **Forward** plays, Bank Select and Program Change included. Of SysEx
  only Chimera's own goes on, by which the hardware stores the sound it has in a slot.

The other parameters have no controller, so the hardware keeps its own values for them,
and the app cannot send it a whole patch. The controllers are always those
of the table above, also when a knob here has learnt another one: a forwarded controller
arrives as it is, and turns there what the table says. What an input plays without Forward,
and what it changes on the panel, is not sent.

When an input goes away, all that is held is let go. **Stop All** does the same and,
as CC 120 does, cuts off what still sounds.

## Files

Chimera's files are in a `chimera/` folder inside the
[config folder](desktop.md#where-files-are-kept). The factory patches are in the
read-only `Factory` folder of its library.

Chimera was an app of its own for a while. Its last sound is copied from there at the
first start. Its settings are not: inputs, clock, volume and the MCP server are those of
this app, which were the Rev2's. An MCP client that was connected to port 7412 has to use
the [address of this app](mcp.md#connecting-a-client) instead. What such a build finds in its files is as it left
it, except that the patch browser and the controllers follow what is changed here.
