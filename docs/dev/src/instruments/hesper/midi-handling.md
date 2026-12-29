# MIDI Handling and Preset Import

How the Rev2 engine and the desktop app treat MIDI input and output. The
message tables themselves are in the [MIDI Spec](../../../guide/instruments/hesper/midi-spec.html); loading banks
into hardware is in [Factory Presets](../../../guide/instruments/hesper/factory-presets.html). The app is described
in [Desktop Application](../../../guide/apps/desktop.html).

## MIDI parameters

The app accepts both the Continuous Controller and NRPN assignments from
Appendix E of the Prophet Rev2 User's Guide. CC mappings cover the guide's
limited controller set; NRPN is the complete path for every corresponding
parameter implemented by this synth. Rev2 raw values are translated into the
app's existing units, such as hertz and seconds.

NRPN selection and Data Entry state is tracked independently for each MIDI
channel. Data Increment, Data Decrement, and the null RPN reset are supported.
Program Edit Buffer SysEx dumps are decoded into a `StoredProgram`: a `Patch` and the
Rev2's sequences, which become [patterns](../../../guide/instruments/hesper/sequencers.html#rev2-sequences). The
app imports both layers independently, including names, key mode, unison,
arpeggiator, Glide, effects, modulation, both sequencers, mode, split point, and
per-oscillator rates. Global device settings remain unsupported. Stored and
edit-buffer dumps also carry Pan Mod Mode and, in chord unison mode, up to four
chord memory notes. The chord byte positions are not in the official
documentation; they are inferred from the factory programs.

## Importing factory presets

Stored Program Data dumps are library imports rather than live edits. There is
no file-open dialog: send a Sequential `.syx` file to a MIDI input port
selected in Settings (with the **Patches** toggle enabled) through a virtual
port or loopback. Download the official banks from Sequential's
[Prophet Rev2 sounds](https://sequential.com/support/download/prophet-rev2-sounds/)
page.

The app accepts both formats:

| Source | SysEx framing | Saved in |
|---|---|---|
| Prophet Rev2 factory banks | `F0 01 2F 02 … F7` (banks 0–3) | `Factory/Prophet-Rev2/Bank 1`–`Bank 4` |
| Prophet Rev2 user banks | `F0 01 2F 02 … F7` (banks 4–7) | `Imports/` |
| Prophet '08 sound bank | `F0 01 23 02 … F7` (banks 0–1) | `Factory/Prophet-08/Bank 1`, `Bank 2` |

Each message is decoded as a complete two-layer program and written
as versioned pretty JSON without changing the active engine or UI. Filenames use the bank label, a
1-based program number, and the embedded Layer A name — for example
`F1-001-LosVangelis2041.json` or `F5-001-Wagnerian.json`. Receiving the same
factory bank and program again overwrites that file. In `Imports/` nothing is
overwritten: a different program of the same name gets a number.

Patches imported from Rev2 or Prophet '08 SysEx by builds that read the packed
high bits in reverse order hold wrong values, including sequences, tempo, and
LFO rates. Send the source banks again to overwrite them.

Native files use schema version 1 and contain `mode`, `split_point`, and
`layers.a` / `layers.b`. Older raw single-`LayerPatch` JSON files are not
accepted; re-import their source programs instead.

Imported patches are saved in the `patches` folder
(see [Where files are kept](../../../guide/apps/desktop.html#where-files-are-kept)).

If the MIDI program import queue fills up, a message is printed to the console.
Send SysEx at a reasonable speed. Hardware program memory accepts both Rev2 and
Prophet '08 Program Data; see [Factory Presets](../../../guide/instruments/hesper/factory-presets.html).

Whole patch loads and initial device synchronization use one Rev2 Program Edit
Buffer SysEx message. The layer bar selects Normal, Stack, or Split playback,
the split point, and which layer the controls edit. Normal gives the selected
layer all 16 voices; Stack and Split render both layers with eight voices each.
Unsupported raw fields are zero. Live UI edits use Layer A NRPNs or the
documented `+2048` Layer B numbers on the selected output channel (1 by default), with NRPN 4190 selecting the
edit layer. Layer Mode and Split Point use program-global NRPN 163 and 171
(CC 18 and 39 also accepted on input). Sequencer Play/Stop uses transient
NRPN 180. Repeated values that quantize to the same Rev2
value are suppressed.
Parameter changes and patches received from MIDI update the local engine and UI
without being copied to MIDI output, preventing feedback loops. The desktop and
Daisy firmware use the same codec, so their parameter numbers and value scaling
remain identical.

The **Send** button in the **Patches** bar of the Sound tab retransmits the current UI
patch as a full Program Edit Buffer without changing local state. Use it to
resynchronize after the connected hardware restarts or otherwise loses its edit
buffer. If the previous output connection became stale, the action reconnects to
the selected output and retries once.
