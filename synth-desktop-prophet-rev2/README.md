# synth-desktop-prophet-rev2

The Prophet Rev2 in the desktop app, as a library: the Rev2 engine on the audio
thread, MIDI in and out, the parameter panels, the sequencer, patch storage and
what the MCP tools for AI sound design do. The window around it and the binary are
[`synth-desktop`](../synth-desktop); everything that names no instrument lives in
[`synth-desktop-core`](../synth-desktop-core).
*Layer: instrument in the desktop app. See the [workspace map](../docs/src/sdk/workspace.md).*

```bash
cargo run --release -p synth-desktop
```

Usage, views and threading are in the book:
[Desktop application](../docs/src/apps/desktop.md) and
[AI Sound Design (MCP)](../docs/src/apps/mcp.md).

| Path | Contents |
| --- | --- |
| [`src/instrument.rs`](src/instrument.rs) | `Rev2`: what the app calls, and in what order |
| [`src/audio_render.rs`](src/audio_render.rs) | The Rev2 engine as the desktop host's renderer: commands in, audio and playback state out |
| [`src/engine.rs`](src/engine.rs) | Bridge between the UI and the audio thread |
| [`src/midi/`](src/midi) | What the Rev2 makes of the messages of the app's MIDI inputs, and its MIDI output |
| [`src/ui/`](src/ui) | Panels, the Rev2's part of the Settings page, what the shared sequencer views ask of the Rev2, Rev2 analysis views |
| [`src/mcp/`](src/mcp) | What the MCP tools do to the Rev2: checking names and values, changing the live patch, the library or a buffer, offline renders, hints for a comparison, and the guides. The tools themselves are in [`synth-desktop`](../synth-desktop/src/mcp) |
| [`src/patch_format.rs`](src/patch_format.rs) | What a Rev2 patch is to the desktop host: its file, its title, its history labels |
| [`src/patch_player.rs`](src/patch_player.rs) | How the engine, MIDI output and layer on screen take a patch of the desktop host's deck, and a Program Change for one layer |
| [`src/patch_store.rs`](src/patch_store.rs) | Opens the desktop host's patch store; factory banks and the library names of received programs |
| [`src/library_migration.rs`](src/library_migration.rs) | One-time move of a flat patch folder into folders |
| [`src/config.rs`](src/config.rs) | The Rev2 settings file, and what older builds had in it that is the app's now |

## Where files are kept

```text
<config root>/
  desktop.json          settings of the app: audio, MIDI, MCP server, window, theme
  desktop.backup.json   a copy of it
  prophet-rev2/
    config.json         engine choices, patch browser and design views
    patch.json          autosaved patch
    patches/            saved patches, in folders (Factory/, Imports/, yours)
    library.json        which patches the AI created
    trash/              deleted patches
    captures/           WAV captures from the MCP server
```

The config root is the platform's config folder, or the folder given with
`--config <dir>`. Settings from an earlier version (one `config.json` at the
root) are not read; the app starts from defaults. Old patches can be moved
into `prophet-rev2/` by hand.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-desktop-prophet-rev2
```
