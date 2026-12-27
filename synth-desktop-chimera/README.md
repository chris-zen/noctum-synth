# synth-desktop-chimera

The desktop app of [Chimera](../synth-chimera), a mono synth in which an exciter
drives a resonator. It plays in real time from a MIDI controller or the computer
keyboard. *Layer: instrument apps. See the [workspace map](../docs/src/sdk/workspace.md).*

```bash
cargo run --release -p synth-desktop-chimera
```

It takes `[--config <dir>] [midi-port] [audio-output]`, as the
Rev2 app does, less its audio input, which Chimera never opens. The audio device is the one in `desktop.json`, shared with the
other apps; the rest is in `chimera/config.json`, including the sound as last
left.

## Panel

| Exciter | Resonator |
| --- | --- |
| Engine: Saw, Noise, Mallet, FM, Wavetable, Additive | Engine: Dry, String, Modal, Filter, Comb, Tube |
| Colour, Shape, Contour, Level | Structure, Brightness, Damping, Level |

Under them, **Play** has Glide, Damper and Legato: see
[Playing](../synth-chimera/README.md#playing).

**More** unfolds the settings that only the chosen engines have, under their
columns: see [Settings of each engine](../synth-chimera/README.md#settings-of-each-engine).
FM Fine and Comb Tuning are shown in semitones (`st`) and Wavetable Detune in
cents, and can be typed so; for the first two, `ct` after a number means cents.

**Clock** is what the arpeggiator, a synced LFO and a synced delay
[share](../synth-chimera/README.md#clock): the BPM; the Division, which is a step
of the arpeggiator and what the length of the LFO counts in; and the Source of
the tempo, Internal or the MIDI clock of an input. While a MIDI clock is followed,
the BPM shows its tempo and cannot be changed.

**Arp** turns the [arpeggiator](../synth-chimera/README.md#arpeggiator) on.
**Arpeggiator** unfolds its mode, range, repeats, Hold and Relatch.
**Effects** unfolds the [delay and the reverb](../synth-chimera/README.md#effects);
each is off while its Mix is 0.

**Modulation** unfolds the LFO (Rate, wave, Retrigger, and Clock Sync with its
Length in steps, which then replaces the Rate), the envelope (Attack,
Decay, Sustain, Release) and the eight routes: see
[Modulation](../synth-chimera/README.md#modulation). Rates and times are shown in
Hz, ms and s and can be typed. Double-click an amount to zero it.

The knobs of each column are in the order that the Micro's four encoders will
use. Double-click a knob to reset it, or type into its value.

**Scope** opens the oscilloscope and spectrum analyser. **Audio and MIDI**
chooses the output device, the sample rate and the MIDI inputs.
Until the choice of inputs is changed, the app listens to every MIDI input port
there is at start.

## Patches

**Save** writes over the loaded patch, or asks for a name if there is none, and
**Save as…** always asks. A `*` after the name marks unsaved changes.
**Patches** (Cmd+O) opens the browser: clicking a patch, or stepping with the
arrows, plays it at once. Enter keeps it; Esc goes back to the sound from before.
Folders, search, rename, duplicate and trash work as in the Rev2 app.

A patch is a JSON file with the extension `.chimera` under `chimera/patches/`.
A field that a file does not have gets its default; the
[format is frozen](../synth-chimera/README.md#frozen-format).

The [factory patches](../synth-chimera/README.md#factory-patches) are in the
`Factory` folder, which is read-only: **Save** on one asks for a new name. At
start the app writes those that are not there, and never over a file that is, so
after an update removing a factory file brings its new version.

## MCP server

**MCP** shows the server's settings; it is off until enabled. It listens on port
7412, so the Rev2 app's server (7411) can run at the same time.

```bash
claude mcp add --transport http noctum-chimera http://127.0.0.1:7412/mcp
```

| Tool | Does |
| --- | --- |
| `describe_synth` | What the synth is and every parameter |
| `get_patch`, `set_params` | Read and change the live sound |
| `list_patches`, `load_patch`, `save_patch` | The patch library |
| `play_note` | Plays on the live synth |
| `render_preview` | Renders offline and measures, with a spectrogram; `mod_wheel` and `aftertouch` set where those stand; `save_wav` keeps the audio in `chimera/captures/`. It runs at the patch's BPM, and stops 1.5 s after the last note unless `duration_s` says otherwise |

`save_patch` replaces only patches saved through these tools since the app
started, unless **Allow the AI to overwrite patches** is ticked and the call asks
to. To open the server to the network, or require a token, set `allow_lan` and
`auth_token` under `mcp` in `chimera/config.json`.

## MIDI

| Message | Does |
| --- | --- |
| Note on and off | Plays; the last key sounds |
| CC 70 to 73 | Exciter Colour, Shape, Contour, Level |
| CC 74 to 77 | Resonator Structure, Brightness, Damping, Level |
| CC 78, 79 | Glide, Damper |
| CC 68 | Legato |
| CC 1 | Mod wheel, a [modulation](../synth-chimera/README.md#modulation) source |
| Channel and polyphonic aftertouch | Aftertouch, a modulation source |
| Pitch bend | Two semitones either way |
| CC 64 | Sustain pedal |
| CC 7 | Volume |
| CC 123 | All notes off |
| CC 120 | All sound off: all notes off, with the echoes and the reverb cut at once |
| CC 121 | Lifts the pedal, centres the pitch wheel, lowers the mod wheel and lets go of the aftertouch |
| Timing clock | Sets the tempo, from the input that is the **Source** in the Clock row |

The clock of one input at a time is followed. Start, Stop and Continue do nothing.
The choice is kept in `chimera/config.json`, not in patches.

To give a knob another controller, click the CC number under it, then turn a
knob of the controller. The settings under **More**, knobs and lists, have none (`no CC`)
until they are given one so; it then turns that setting whatever engine is chosen. A
setting that goes out of view before a controller moves stops waiting for it. **Default CCs** restores the table above; it is also
what gives Glide and Damper theirs if the app has been used before they existed.
A knob whose controller has got a fixed meaning since, as CC 68 has, loses it.
The mod wheel and aftertouch move only what a route gives them. The LFO and
envelope knobs have no controller, nor do those of the arpeggiator and the
effects. When an input goes away, its notes, pedal,
wheels and aftertouch are let go. The **All notes off** button does the same and,
as CC 120 does, cuts off what still sounds.

## Computer keyboard

With **Computer keyboard** ticked, the row from `A` plays notes, `Z` and `X`
change the octave, and `C` and `V` the velocity.

## Code

| File | Contents |
| --- | --- |
| [`audio_render.rs`](src/audio_render.rs) | The render closure; it allocates nothing, which a test checks |
| [`engine.rs`](src/engine.rs) | Queues between the UI, MIDI and audio threads |
| [`midi.rs`](src/midi.rs) | Notes, the CC map and learning |
| [`patches.rs`](src/patches.rs) | The patch files, on the shared library |
| [`mcp/`](src/mcp) | The server's tools, what they do to the app, and offline renders |
| [`ui/`](src/ui) | The window, the playing panel and the settings |
