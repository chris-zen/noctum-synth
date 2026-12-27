# synth-desktop-chimera

The desktop app of [Chimera](../synth-chimera), a mono synth in which an exciter
drives a body. It plays in real time from a MIDI controller or the computer
keyboard. *Layer: instrument apps. See the [workspace map](../docs/src/sdk/workspace.md).*

```bash
cargo run --release -p synth-desktop-chimera
```

It takes `[--config <dir>] [midi-port] [audio-output]`, as the
Rev2 app does, less its audio input, which Chimera never opens. The audio device is the one in `desktop.json`, shared with the
other apps; the rest is in `chimera/config.json`, including the sound as last
left.

## Panel

| Exciter | Body |
| --- | --- |
| Engine: Saw, Noise, Mallet, FM, Wavetable, Additive | Engine: Dry, String, Modal, Filter, Comb, Tube |
| Colour, Shape, Contour, Level | Structure, Brightness, Damping, Level |

Under them, **Play** has Glide, Damper and Legato: see
[Playing](../synth-chimera/README.md#playing).

The knobs of each column are in the order that the Micro's four encoders will
use. Double-click a knob to reset it, or type into its value.

**Scope** opens the oscilloscope and spectrum analyser. **Audio and MIDI**
chooses the output device, the sample rate and the MIDI inputs. Until that
choice is changed, the app listens to every MIDI input port there is at start.

## Patches

**Save** writes over the loaded patch, or asks for a name if there is none, and
**Save as…** always asks. A `*` after the name marks unsaved changes.
**Patches** (Cmd+O) opens the browser: clicking a patch, or stepping with the
arrows, plays it at once. Enter keeps it; Esc goes back to the sound from before.
Folders, search, rename, duplicate and trash work as in the Rev2 app.

A patch is a JSON file with the extension `.chimera` under `chimera/patches/`.
A field that a file does not have gets its default.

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
| `render_preview` | Renders offline and measures, with a spectrogram; `save_wav` keeps the audio in `chimera/captures/` |

`save_patch` replaces only patches saved through these tools since the app
started, unless **Allow the AI to overwrite patches** is ticked and the call asks
to. To open the server to the network, or require a token, set `allow_lan` and
`auth_token` under `mcp` in `chimera/config.json`.

## MIDI

| Message | Does |
| --- | --- |
| Note on and off | Plays; the last key sounds |
| CC 70 to 73 | Exciter Colour, Shape, Contour, Level |
| CC 74 to 77 | Body Structure, Brightness, Damping, Level |
| CC 78, 79 | Glide, Damper |
| CC 68 | Legato |
| Pitch bend | Two semitones either way |
| CC 64 | Sustain pedal |
| CC 7 | Volume |
| CC 120, 123 | All notes off |
| CC 121 | Lifts the pedal and centres the pitch wheel |

To give a knob another controller, click the CC number under it, then turn a
knob of the controller. **Default CCs** restores the table above; it is also
what gives Glide and Damper theirs if the app has been used before they existed.
A knob whose controller has got a fixed meaning since, as CC 68 has, loses it.
The mod wheel and aftertouch do nothing yet. When an input goes away, its notes,
pedal and wheel are let go, as **All notes off** does.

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
