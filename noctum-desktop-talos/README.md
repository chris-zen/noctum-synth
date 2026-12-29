# noctum-desktop-talos

[Talos](../noctum-talos) in the desktop app, as a library: its engine on the audio
thread, its panel with pads, what controllers do, and its programs. The window around it
and the binary are [`noctum-desktop`](../noctum-desktop); everything that names no
instrument lives in [`noctum-desktop-core`](../noctum-desktop-core).
*Layer: instrument in the desktop app. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```bash
cargo run --release -p noctum-desktop
```

How to play it is in the book: [Talos on the Desktop](../docs/user/src/instruments/talos/desktop.md)
and [Talos MIDI](../docs/user/src/instruments/talos/midi.md).

| Path | Contents |
| --- | --- |
| [`src/instrument.rs`](src/instrument.rs) | `Talos`: what the app calls, and in what order |
| [`src/audio_render.rs`](src/audio_render.rs) | The engine as the desktop host's renderer |
| [`src/engine.rs`](src/engine.rs) | Queues between the UI, MIDI and audio threads |
| [`src/midi.rs`](src/midi.rs) | Hits, pattern and program changes, the CC map and what learns from it |
| [`src/output.rs`](src/output.rs) | `Control`, which plays the engine and the hardware on the MIDI output, and what that is told |
| [`src/ui/`](src/ui) | The Sound page ([`panel.rs`](src/ui/panel.rs) lays it out, [`controls.rs`](src/ui/controls.rs) ties each control to its parameter), Talos as the host of the sequencer views ([`sequencer.rs`](src/ui/sequencer.rs)), and its part of the Settings page |
| [`src/patch_format.rs`](src/patch_format.rs), [`src/patch_player.rs`](src/patch_player.rs) | What a program is to the desktop host's deck, and how the engine takes one |
| [`src/patch_store.rs`](src/patch_store.rs) | The library with the factory programs, and their numbers for Program Change |
| [`src/mcp/`](src/mcp) | What the MCP tools do to Talos, its description and guides, and offline renders |
| [`src/config.rs`](src/config.rs) | The settings file |

Which pattern is selected is part of a program, but choosing one by MIDI is playing: it
neither marks the program as changed nor makes a step in the history.

## Where files are kept

```text
<config root>/
  talos/
    config.json     controllers of the knobs, when patterns change, patch browser
    patch.json      autosaved program
    history.json    earlier states of the program
    patches/        saved programs (.talos, JSON), in folders (Factory/, yours)
    trash/          deleted programs
```

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-desktop-talos
```

`src/ui/layout_records/` holds what the pages paint, text by text. After an intended
change, rewrite them and review the diff:

```bash
UPDATE_LAYOUT_RECORDS=1 cargo test -p noctum-desktop-talos layout_record
```
