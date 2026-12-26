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
left. There are no patches to save or load yet.

## Panel

| Exciter | Body |
| --- | --- |
| Engine: Saw, Noise | Engine: Dry, String, Modal |
| Colour, Shape, Contour, Level | Structure, Brightness, Damping, Level |

The knobs of each column are in the order that the Micro's four encoders will
use. Double-click a knob to reset it, or type into its value.

**Scope** opens the oscilloscope and spectrum analyser. **Audio and MIDI**
chooses the output device, the sample rate and the MIDI inputs. Until that
choice is changed, the app listens to every MIDI input port there is at start.

## MIDI

| Message | Does |
| --- | --- |
| Note on and off | Plays; the last key sounds |
| CC 70 to 73 | Exciter Colour, Shape, Contour, Level |
| CC 74 to 77 | Body Structure, Brightness, Damping, Level |
| CC 64 | Sustain pedal |
| CC 7 | Volume |
| CC 120, 123 | All notes off |

To give a knob another controller, click the CC number under it, then turn a
knob of the controller. **Default CCs** restores the table above. Pitch bend,
the mod wheel and aftertouch do nothing yet.

## Computer keyboard

With **Computer keyboard** ticked, the row from `A` plays notes, `Z` and `X`
change the octave, and `C` and `V` the velocity.

## Code

| File | Contents |
| --- | --- |
| [`audio_render.rs`](src/audio_render.rs) | The render closure; it allocates nothing, which a test checks |
| [`engine.rs`](src/engine.rs) | Queues between the UI, MIDI and audio threads |
| [`midi.rs`](src/midi.rs) | Notes, the CC map and learning |
| [`ui/`](src/ui) | The window, the playing panel and the settings |
