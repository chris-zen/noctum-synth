# noctum-desktop

Noctum, the desktop app: one window, one audio session and one top bar for every
instrument. The one crate that knows all instruments; each is a library
(`noctum-desktop-hesper`, `noctum-desktop-selkie`) on top of
[`noctum-desktop-core`](../noctum-desktop-core), which holds everything that names
no instrument.
*Layer: desktop app. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```bash
cargo run --release -p noctum-desktop
```

Usage, views and threading are in the book:
[Desktop application](../docs/user/src/apps/desktop.md) and
[AI Sound Design (MCP)](../docs/user/src/apps/mcp.md).

| Path | Contents |
| --- | --- |
| [`src/app.rs`](src/app.rs) | The window: audio session, computer keyboard, analysis window, saving, the order of a frame, and the switch to another instrument |
| [`src/instrument.rs`](src/instrument.rs) | `enum Instrument`: what the app asks of an instrument on the UI thread. `Instruments`: all of them, and which is selected |
| [`src/engine.rs`](src/engine.rs) | The same for the audio thread: which engine a session builds, and the queues to each |
| [`src/midi.rs`](src/midi.rs) | The MIDI inputs, which stay open whichever instrument plays, and the way from them into each instrument |
| [`src/mcp/`](src/mcp) | The MCP server: its tools with their arguments and descriptions, the references and attempts of each instrument, the enums `Guide` and `Snapshot` for what an instrument says and renders without the UI thread, and what each client knows of which instrument is selected (`desks.rs`) |
| [`src/ui/`](src/ui) | Top bar, status bar, Settings page and analysis window |
| [`src/cli.rs`](src/cli.rs) | Command line |

To add an instrument, add a variant to the enums in `instrument.rs`, `engine.rs`
and `mcp/`; the compiler lists the rest. Its receiver for the MIDI inputs goes into
`InstrumentInputs` in `midi.rs`.

## Tests

```bash
cargo test -p noctum-desktop
```

[`src/app_tests.rs`](src/app_tests.rs) runs the whole app without a window or a
sound card: it draws frames, clicks and types, and runs the audio callback, which
must neither allocate nor free. The bars and the app's settings are compared with the drawing records in
`src/ui/layout_records/`; each instrument records its own pages.

[`src/switch_tests.rs`](src/switch_tests.rs) selects one instrument after the other in
that app: what a switch ends, what it keeps, and what happens if it fails.

[`src/midi_tests.rs`](src/midi_tests.rs) plays MIDI devices that are not there: what
comes in, what the engine and the UI make of it and what goes out is compared with
the records in `src/midi_records/`. [`src/midi_switch_tests.rs`](src/midi_switch_tests.rs)
does the same with hardware for each instrument: where a message goes, by the table in the
[user's guide](../docs/user/src/apps/desktop.md#settings), and what a switch sends.

[`src/mcp_tests.rs`](src/mcp_tests.rs) is an MCP client of the whole app, on a free
port and with a folder of its own. What clients are told (tools, argument schemas,
instructions, resources, prompts) and the answers to the calls in
`src/mcp_records/calls.txt` are compared with the other records there. After a change
that is meant, `UPDATE_LAYOUT_RECORDS=1` writes them again, as it does the drawing
records.

[`src/mcp_switch_tests.rs`](src/mcp_switch_tests.rs) has such clients while one instrument
or the other is selected: the answers of Selkie to `src/mcp_records/selkie_calls.txt`,
that no tool touches the other instrument, and what clients hear of a switch.
