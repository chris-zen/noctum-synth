# noctum-desktop-selkie

[Selkie](../noctum-selkie) in the desktop app, as a library: its engine on the audio
thread, its panel, what controllers do, and its patches. The window around it and the
binary are [`noctum-desktop`](../noctum-desktop); everything that names no instrument
lives in [`noctum-desktop-core`](../noctum-desktop-core).
*Layer: instrument in the desktop app. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```bash
cargo run --release -p noctum-desktop
```

How to play it is in the book: [Selkie in the app](../docs/user/src/instruments/selkie/desktop.md).

| Path | Contents |
| --- | --- |
| [`src/instrument.rs`](src/instrument.rs) | `Selkie`: what the app calls, and in what order |
| [`src/audio_render.rs`](src/audio_render.rs) | The engine as the desktop host's renderer. It allocates nothing, which a test checks |
| [`src/engine.rs`](src/engine.rs) | Queues between the UI, MIDI and audio threads |
| [`src/midi.rs`](src/midi.rs) | Notes, the CC map and what learns from it |
| [`src/output.rs`](src/output.rs) | `Control`, which plays the engine and the hardware on the MIDI output, and what that is told |
| [`src/ui/`](src/ui) | The Sound page ([`panel.rs`](src/ui/panel.rs) lays it out, [`controls.rs`](src/ui/controls.rs) ties each control to its parameter), Selkie as the host of the sequencer views ([`sequencer.rs`](src/ui/sequencer.rs)), and its part of the Settings page |
| [`src/patch_format.rs`](src/patch_format.rs), [`src/patch_player.rs`](src/patch_player.rs) | What a patch is to the desktop host's deck, and how the engine takes one |
| [`src/patch_store.rs`](src/patch_store.rs) | The library with the factory patches, and the live patch as an older build left it |
| [`src/mcp/`](src/mcp) | What the MCP tools do to Selkie, its description and guides, and offline renders |
| [`src/config.rs`](src/config.rs) | The settings file |

## MIDI

The messages Selkie answers to and sends are in the book:
[MIDI](../docs/user/src/instruments/selkie/desktop.md#midi).

## Where files are kept

```text
<config root>/
  selkie/
    config.json     controllers of the knobs, patch browser
    patch.json      autosaved patch
    history.json    earlier states of the patch
    patches/        saved patches, in folders (Factory/, yours)
    trash/          deleted patches
```

Selkie was an app of its own, which kept its live patch and settings such as the MIDI
inputs in `config.json`. The patch is copied to `patch.json` at the first start. The
settings are not used: those of the app, in `desktop.json`, are for every instrument. All
the old entries stay in the file, so that such a build still starts as it was left.

A patch is a JSON file with the extension `.selkie`. A field that a file does not have
gets its default; the [format is frozen](../noctum-selkie/README.md#frozen-format). At
each start the [factory patches](../noctum-selkie/README.md#factory-patches) that are not
there are written, and never over a file that is, so after an update removing a factory
file brings its new version.

## Tests

```bash
cargo test -p noctum-desktop-selkie
```

`src/ui/layout_records/` holds what the pages paint, text by text. After an intended
change, rewrite them and review the diff:

```bash
UPDATE_LAYOUT_RECORDS=1 cargo test -p noctum-desktop-selkie layout_record
```
