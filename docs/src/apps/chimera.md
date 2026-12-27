# Chimera App

`synth-desktop-chimera` plays [Chimera](../instruments/chimera/overview.md) from
a MIDI controller or the computer keyboard.

```bash
cargo run --release -p synth-desktop-chimera
```

The window has an exciter and a resonator column, each an engine selector and
four knobs, a row for how the keys play, one for the clock, and folded sections
for the settings that only the chosen engines have, modulation, the arpeggiator and the effects. It saves and browses patches as the
[Rev2 app](desktop.md#patches-bar-and-browser) does, with the factory patches in
a read-only `Factory` folder. Its files are in a `chimera/` folder inside the
[config folder](desktop.md#where-files-are-kept); audio device settings are
shared with the Rev2 app.

## AI sound design

It has its own [MCP](https://modelcontextprotocol.io) server, off until enabled,
on port 7412, so that both apps can serve at once.

```bash
claude mcp add --transport http noctum-chimera http://127.0.0.1:7412/mcp
```

The panel, the MIDI controller map and the server's tools are listed in the
[app's README](../../../synth-desktop-chimera/README.md).
