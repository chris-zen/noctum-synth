# noctum-desktop-core

What every instrument in the desktop app shares. It opens audio devices and
MIDI ports, draws the analysis views, handles the windows and the config
folder, keeps the live patch with its library and history, draws the pattern
sequencer's views, and carries
the MCP transport and what its tools can ask of an instrument. It never names one
and does not depend on [`noctum-hesper`](../noctum-hesper): Cargo enforces that, the same
way it keeps [`noctum-core`](../noctum-core) from naming one.
*Layer: desktop host. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

| Module | Contents |
| --- | --- |
| [`audio`](src/audio.rs) | Device lists, the output and input streams on the cpal thread, channel-pair routing, and `AudioManager`, which restarts a session when the device settings change |
| [`device_settings`](src/device_settings.rs) | A device's own settings and status, in the device panel |
| [`front_panel`](src/front_panel.rs) | A window with a device's screen and its encoders |
| [`render`](src/render.rs) | What surrounds an instrument in the audio callback: `HostRenderer` with the input mix, the capture for the analysis, output routing and timing, and `RenderBridge`, the UI's side of it. `Monitor` is the choice of what the speakers play |
| [`host`](src/host.rs) | What the app and an instrument tell each other: `HostState` with the settings, the audio session, the tab, the source and the master volume, `InstrumentInfo`, `EngineStatus` and `WindowSettings` |
| [`midi`](src/midi.rs) | Port lists, `MidiInputPorts` (one connection per configured input), `InputReceiver` (an instrument at one of them), `route` (what it hears of a message and what goes on to its hardware), `MidiOutputHandle`, which ends what the device holds before its messages are cut off, and the MIDI clock worker |
| [`analysis`](src/analysis) | Oscilloscope, spectrum, spectrum analyzer, VU meter, and the real-time view |
| [`viewport`](src/viewport.rs) | Main and deferred windows, remembered geometry |
| [`library`](src/library) | Patches in folders: validated paths, the store (save, move, trash, read-only factory content), search, `library.json`, and the [browser and Save As widgets](src/library/ui) |
| [`patches`](src/patches) | `PatchDeck`, the live patch with its library, history and browser: stepping, browsing, Init, Save As, undo, redo and the history list, and `patch_bar`, the bar that shows it and says why a save, a library action or an instrument's button failed. Under them `PatchStore` (loaded patch, saving, importing, the autosave `patch.json`) and `History` (`history.json`) |
| [`sequencer`](src/sequencer) | The pattern editor with its list of patterns, and the bar with tempo, transport and, away from that list, a choice of pattern. An instrument with a sequencer implements `SequencerHost` |
| [`widgets`](src/widgets.rs) | Knobs, toggles and framed buttons, and how knob readouts format and parse Hz, seconds, note names and dB. They return the change and leave sending it to the app |
| [`layout`](src/layout.rs), [`icons`](src/icons.rs) | Module frames, rows of equal height, control cells, and icon buttons |
| [`device`](src/device.rs) | The panel of a Noctum device over MIDI: send it the live patch, fetch one, back up and restore its programs |
| [`midi_learn`](src/midi_learn.rs) | The CC map of an instrument's knobs, and the menu of a knob where a controller is learnt or forgotten |
| [`theme`](src/theme.rs) | Colours by role, for panels and plots |
| [`config`](src/config.rs) | Config root, per-instrument folder, `DesktopSettings` with its `MidiSettings`, and the settings file reader |
| [`settings`](src/settings) | The panels of the Settings page for MIDI, audio, the MCP server and the theme, and the panel and list an instrument draws its own with |
| [`mcp`](src/mcp) | MCP server settings and the Streamable HTTP transport; `manager`, which starts and stops the server and holds the queue to the UI thread; `op`, what the tools ask of an instrument (`McpOp`, `McpReply`); `library`, `buffers`, `params` and `hints`, the parts of an answer that are alike for every instrument; note names, references with their attempts, and the analysis types the tools return |
| [`note_name`](src/note_name.rs) | Note number to name |
| [`layout_record`](src/layout_record.rs), [`allocations`](src/allocations.rs) | For tests, with the feature `test-support`: pages drawn without a window and compared with a record, and a count of allocations. `AudioManager::offline` runs an app without a sound card, and `midi::offline` with MIDI devices that the test plays |

## What an instrument supplies

The host runs code it does not know through closures, passed as generic
parameters so the audio thread pays for no `dyn` call:

- **Audio.** `render::start` takes a `rebind` closure, which creates what the
  instrument needs on the audio thread before each session, and a `build` closure,
  which turns that plus the device's sample rate and the instrument's own `options` into
  the instrument's renderer. That is a type with the `Render` trait: `prepare`
  takes the queued messages, `render` fills the mix, `finish` reports back. The
  host keeps `options` with the device settings and hands it back untouched.
- **MIDI.** `MidiInputPorts::sync` takes a factory that makes one handler per
  port. The handler gets raw bytes and gives them to an `InputReceiver` of the
  instrument that plays, with `InputContext::deliver`. That obeys the switches and the
  channel of the input, passes on what is forwarded, and gives the instrument its
  clock, patches and controls to decode. For this the instrument says in `Listening`
  which channels its parts have and which SysEx is its own. `sync` and `tick` return
  `InputChanges`: the inputs whose notes the instrument has to end on its output.
  `MidiOutputState<X>` keeps the instrument's own state in `X`.
- **MCP.** Answers to `mcp::op::McpOp`, on the UI thread. The names and values in it
  are as the client wrote them; the instrument checks them and says what it would
  have accepted. The tools are the app's: `mcp::manager::McpServerManager` serves any
  rmcp service on the configured port, made anew for each client, with a queue for any type of operation.
- **Patches.** A `PatchFormat`: the patch, the serde type its files hold, its
  title and how the history names its values. A `PatchPlayer`: how the engine
  and the MIDI output take a patch the deck loads, restores or reverts.
- **Patch bar.** To `patch_bar`: the patch that Init loads, and a closure that
  draws the instrument's own buttons in it.
- **Sequencer.** `sequencer::SequencerHost`: the pattern banks of its layers, where
  edits go, record, run, playback, tempo and the targets of parameter rows.
- **Panels.** The instrument draws its own pages with egui, using the parts
  above. The window around them is [`noctum-desktop`](../noctum-desktop)'s.

## Config folder

`config_root()` is the `--config` folder if one was given, else the platform's
config folder for Noctum, with a folder inside it for each instrument.
`DesktopSettings` is saved in `desktop.json` at the root: what is
the same for every instrument, from the audio device to the MIDI inputs, the MCP
server and how the window was left. The MIDI outputs are in it too, one for each
instrument by the name of its folder. `DesktopSettings::load` fills in what the
file does not have yet, once, from entries that an instrument's file had before.
`SettingsFile<T>` reads and writes a JSON file; entries this build
cannot read or has no field for stay in the file as they were. A file that is no
JSON is an error, and is not written over. Only the user can read what it writes.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-desktop-core
```
