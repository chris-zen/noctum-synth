# synth-desktop-prophet-rev2

The Prophet Rev2 desktop app: the Rev2 engine on the audio thread, MIDI in and
out, the parameter panels, the sequencer, patch storage and the MCP tools for
AI sound design. Everything that does not name the Rev2 lives in
[`synth-desktop-core`](../synth-desktop-core).
*Layer: instrument app. See the [workspace map](../docs/src/sdk/workspace.md).*

```bash
cargo run --release -p synth-desktop-prophet-rev2
```

Usage, views and threading are in the book:
[Desktop application](../docs/src/apps/desktop.md) and
[AI Sound Design (MCP)](../docs/src/apps/mcp.md).

| Path | Contents |
| --- | --- |
| [`src/audio_render.rs`](src/audio_render.rs) | The Rev2 engine as the desktop host's renderer: commands in, audio and playback state out |
| [`src/engine.rs`](src/engine.rs) | Bridge between the UI and the audio thread |
| [`src/midi/`](src/midi) | Rev2 MIDI handling on top of the host's ports |
| [`src/ui/`](src/ui) | Panels, Settings page, sequencer view, Rev2 analysis views |
| [`src/mcp/`](src/mcp) | MCP tools, rendering and sound-design guides |
| [`src/patch_format.rs`](src/patch_format.rs) | What a Rev2 patch is to the desktop host: its file, its title, its history labels |
| [`src/patch_player.rs`](src/patch_player.rs) | How the engine, MIDI output and layer on screen take a patch of the desktop host's deck, and a Program Change for one layer |
| [`src/patch_store.rs`](src/patch_store.rs) | Opens the desktop host's patch store; factory banks and the library names of received programs |
| [`src/library_migration.rs`](src/library_migration.rs) | One-time move of a flat patch folder into folders |
| [`src/config.rs`](src/config.rs) | The Rev2 settings file |

## Where files are kept

```text
<config root>/
  desktop.json          audio devices, stereo pairs, sample rate, theme
  prophet-rev2/
    config.json         MIDI, MCP server, window layout, engine choices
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
