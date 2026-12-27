# synth-desktop

Noctum, the desktop app: one window, one audio session and one top bar for every
instrument. The one crate that knows all instruments; each is a library
(`synth-desktop-prophet-rev2`) on top of
[`synth-desktop-core`](../synth-desktop-core), which holds everything that names
no instrument.
*Layer: desktop app. See the [workspace map](../docs/src/sdk/workspace.md).*

```bash
cargo run --release -p synth-desktop
```

Usage, views and threading are in the book:
[Desktop application](../docs/src/apps/desktop.md).

| Path | Contents |
| --- | --- |
| [`src/app.rs`](src/app.rs) | The window: audio session, computer keyboard, analysis window, saving, and the order of a frame |
| [`src/instrument.rs`](src/instrument.rs) | `enum Instrument`: what the app asks of an instrument on the UI thread |
| [`src/engine.rs`](src/engine.rs) | The same for the audio thread: which engine a session builds, and the queues to each |
| [`src/ui/`](src/ui) | Top bar, status bar, Settings page and analysis window |
| [`src/cli.rs`](src/cli.rs) | Command line |

To add an instrument, add a variant to the enums in `instrument.rs` and
`engine.rs`; the compiler lists the rest.

## Tests

```bash
cargo test -p synth-desktop
```

[`src/app_tests.rs`](src/app_tests.rs) runs the whole app without a window or a
sound card: it draws frames, clicks and types, and runs the audio callback, which
must neither allocate nor free. The bars and the app's settings are compared with the drawing records in
`src/ui/layout_records/`; each instrument records its own pages.
