# Adding an Instrument

The Rust workspace holds two kinds of crate: `noctum-core`, with parts any
synthesizer could use, and instrument crates built from them. This page says
how an instrument crate is organised and what adding a second instrument, also to
the desktop app, involves. The crate map is in the
[Workspace Map](workspace.md); what is shared is in
[Shared Parts](shared-parts.md).

Three instrument crates exist: `noctum-hesper`, with Hesper and a
Prophet '08 program importer, [`noctum-selkie`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-selkie), a
synth of exciters and resonators with its own front panel and Daisy firmware, and
[`noctum-talos`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-talos), a drum synth on the desktop. The shared set was shaped by the
first and is only starting to be used by the second, so expect it to change.

## The two kinds of crate

```text
noctum-core/src/                  shared; names no instrument
├── math/, dsp/                  vectors, oscillators, filters, envelopes, LFOs
│                                and effect blocks (dsp/effects/)
├── arp.rs                       arpeggiator and its settings (ArpMode, ArpParams)
├── pressed_keys.rs              held-key order and KeyMode
├── tempo.rs                     ClockDivision, DEFAULT_TEMPO_BPM
├── step_clock.rs                step clock driven by tempo or MIDI clock
├── voice/                       voice-block size, per-voice note and gate state
├── midi/clock.rs                MIDI clock follower
└── control_clock.rs, rate_adapter.rs, tuning.rs, fixed_index_list.rs, profiling.rs

noctum-hesper/src/               depends on noctum-core
├── instrument/                  Hesper
├── prophet_08/                  Prophet '08 program importer (into a Hesper patch)
└── program.rs                   glue: a dump is a program of one of the two
```

Two rules keep them apart:

- **Naming.** An instrument crate is named after the name on the front panel,
  without the maker: `noctum-hesper`. An importer of another synth's
  programs is a module named after that synth: `prophet_08`.
- **Dependencies.** Shared code never names an instrument, and Cargo enforces
  it: `noctum-core` cannot depend on `noctum-hesper`, so it could not name it if
  it tried. An instrument may use shared code and, when its module
  documentation says so, another instrument in the same crate.

```text
prophet_08  ──uses──►  instrument  ──uses──►  noctum-core
```

`program.rs` is the one file that names several instruments: it tells a Rev2
program dump from a Prophet '08 one for hosts that import either.

## How an instrument crate is organised

`noctum_hesper::instrument`, described here, is the model for a large instrument; for
a small one see [`noctum-selkie`](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md). Its
names are re-exported flat, so a host writes
`noctum_hesper::instrument::{Synth, ControlMessage, ParamId, Patch}`.

| File | Contents |
| --- | --- |
| `param_id.rs`, `param_spec.rs` | The parameter list: `ParamId`, its number as the shared `ParamIndex`, and `PARAMS`, the shared `ParamTable` with each parameter's key, range, unit and description. |
| `patch.rs`, `program.rs` | `LayerPatch` (one layer's sound) and `Patch` (two layers, mode, split point); modulation sources, destinations and matrix. |
| `patch_storage.rs` | Compact, versioned patch record for non-volatile program storage. |
| `units.rs` | Conversions between Prophet panel values and engine units (cutoff, envelope times), and SysEx packing. |
| `midi/` | CC and NRPN decoding and encoding, program SysEx to and from `StoredProgram`. |
| `sequencer/` | The two sequences of a Rev2 program, and their conversion to and from the shared patterns. |
| `voice/` | The voice chain: `VoiceDriver`, `VoiceBlock`, modulation, the source engines, and the filter, amplifier, pan, envelope and LFO wrappers. |
| `layer.rs`, `layer/pattern.rs`, `layer/sequencers.rs`, `layer/phases.rs` | `Layer`: one layer's patch, parameters, arpeggiator and patterns around a shared `NotePlayer`, which plays its notes on its region of the shared `VoicePool`; its pattern and arpeggiator stepped one frame at a time without the voices, and what the render phases read from it. |
| `control.rs`, `global_param.rs` | What hosts send: the shared `ControlMessage`, whose numbers are turned into Hesper's enums and back; `GlobalParam` and `GLOBAL_PARAMS`, the parameters of the whole instrument. |
| `effects.rs` | The effect section: `EffectType`, `EffectParams`, the mix and the two effect knobs mapped onto the blocks in `noctum_core::dsp::effects`, and clock sync for the delays. |
| `engine/layer_setup.rs` | The keyboard modes (Normal, Stack, Split) and Multi Mode as `LayerZones`: which layers play, on which keys and MIDI channels, with which voices. |
| `engine.rs`, `engine/phases.rs` | `Synth`: layers, effects memory, MIDI clock, limiter, rendering: one sample at a time, or in phases whose voice and effects chains a `JobRunner` runs, possibly on several threads (feature `render-phases`; see [Engine Architecture](../instruments/hesper/engine-architecture.md#rendering-a-period)). |

`prophet_08` contains only `midi/`. It is not an instrument: it decodes a
Prophet '08 program dump into a Hesper `Patch`, using its parameter and
modulation types throughout, and that is why it depends on `instrument`.

## Cargo features

`engine-analog` and `engine-analog-fast` are features of `noctum-hesper`.
They select which source engines (the oscillator section of a voice) are
compiled into `instrument`; at least one is required and `engine-all` enables both.
They do not select an instrument: `instrument` and `prophet_08` are always compiled.

The build-shape features are listed in [Shared Parts](shared-parts.md#build-features).

## A front panel

A hardware front panel is a third crate, `noctum-<name>-panel`, on
[`noctum-panel`](https://github.com/chris-zen/noctum-synth/blob/main/noctum-panel/README.md) and the instrument. The shared
crate has the menu, patch browser, parameter pages, drawing and encoder decoding.
The instrument's crate implements `nav::InstrumentUi`:

- its pages, as data, and the knobs that data cannot describe;
- its banks of stored patches;
- the copy of the playing patch that the audio task hands over (`Mirror<T>`);
- its pictures and views of its own.

[`noctum-selkie-panel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-selkie-panel) is the smaller of the two
examples. Tests draw every screen on a computer and compare hashes.

A firmware then needs, as
[`src/ui/display/selkie.rs`](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/src/ui/display/selkie.rs)
shows on the Daisy: a screen task of its own that implements `Host`, the `Feed`
and `UiStatus` reports in the audio task, and on the Daisy the linker rules that
put the new crate in D2 SRAM.

## Hosts

The desktop app follows the same split: a shared host, a library per instrument,
and one crate that knows them all.

```text
noctum-desktop-core/src/          shared; names no instrument
├── audio.rs, midi.rs            devices, streams, ports, MIDI clock
├── render.rs                    input mix, analysis capture and timing around an instrument
├── host.rs                      what the app and an instrument tell each other
├── analysis/, viewport.rs       oscilloscope, spectrum, VU meter, windows
├── config.rs                    config root, the app's settings, settings files
├── settings/                    their panels on the Settings page
├── library/, patches/           patch files, live patch, patch bar, browser, history
├── sequencer/                   pattern editor, list of patterns, transport bar
├── widgets.rs, layout.rs        knobs and toggles, module frames
├── midi_learn.rs                CC map of the knobs, and the menu of a knob
├── icons.rs, theme.rs           icon buttons, colours by role
└── mcp/                         MCP transport and queue, McpOp, note names, analysis types

noctum-desktop-hesper/src/  depends on noctum-desktop-core and noctum-hesper
├── instrument.rs                Hesper: what the app calls on the UI thread
├── audio_render.rs, engine.rs   Hesper's engine as the host's renderer, and its queues
├── midi/, mcp/                  Hesper's MIDI decoding and output, what MCP tools do to it
├── ui/sequencer.rs              Hesper as the host of the sequencer views
└── ui/, patch_*.rs              panels, its own settings, patch format, store, player

noctum-desktop-selkie/src/       the same for Selkie, which has less of it
noctum-desktop-talos/src/        and for Talos, which has pads and drum rows

noctum-desktop/src/               depends on all; the binary
├── main.rs, cli.rs              start, command line
├── app.rs, ui/                  the window: bars, Settings page, analysis, saving
├── instrument.rs                enum Instrument, for the UI thread, and which is selected
├── midi.rs                      the MIDI inputs, and who hears them
├── mcp/                         the MCP server: tools, references, Guide and Snapshot
└── engine.rs                    enums RenderOptions and Renderer, for the audio thread
```

`noctum-desktop-core` cannot depend on `noctum-hesper`, so it cannot name
Hesper either. It runs the instrument's code through type parameters: a renderer
with the `Render` trait for the audio thread and an `InputReceiver` per MIDI input
port. Its patches it knows through two more
traits: `PatchFormat` (the files) and `PatchPlayer` (how to sound one).

A new instrument gets a library of its own, `noctum-desktop-<name>`, with a
struct whose methods have the names in `noctum-desktop/src/instrument.rs`; the
comments there say what each is for and when it is called. The app holds the
instruments in enums, and every call is a `match`, so once the variants are there
the compiler lists what is missing. The methods get a `HostState`, in which the
instrument reads the master volume, the source and the audio session, and asks for
the audio to be started again. The app plays one instrument at a time. When another is
selected, the old one gets `leave` and `save`, and the new one `start` and
`audio_started` once its engine plays; the others are not called at all meanwhile.

The app also holds the MIDI inputs, in `noctum-desktop/src/midi.rs`. Each open port
has a receiver of every instrument and gives a message to that of the one that
plays, on the thread of the port. Where a message goes is decided in
`noctum_desktop_core::midi::route`, the same for every instrument; the receiver only
says which channels its parts have and which SysEx is its own. The MIDI output is the
instrument's own. It remembers what the hardware holds, and the instrument closes it
with `connect(None)`, which ends all of that first. If its hardware can be told how to treat
a clock, it sets `MidiState::output_clock`, and Settings shows that choice.

The MCP tools are the app's, in `noctum-desktop/src/mcp/`, and the same for every
instrument. A call becomes an `McpOp` with the names and values the client wrote. The
UI thread hands it to the instrument once a frame, after `tick`, and the instrument
checks it, does it and answers with JSON, or with an error that says what it would
have accepted. What it does not have it refuses. Two enums hold what the server's
threads need without the UI thread: `Guide` describes the parameters, and `Snapshot`
is a copy of the sound that renders on an engine of its own.

The server runs on when another instrument is selected, so nothing in it may keep to the
one it started with. A call looks up the selected instrument when it comes in, and stays
with it: its folder, references and attempts are in `mcp/desks.rs`, and an operation that
reaches the UI thread after a switch is not done. The descriptions of the tools are one
fixed list with Hesper's names as examples; what a new instrument means by them belongs in
its `describe`.

An instrument with a sequencer says so in `InstrumentInfo::sequencer`, keeps a
`noctum_desktop_core::sequencer::PatternView` and implements `SequencerHost` over
what holds its patterns and plays them: the layers and their pattern banks, edits
to pass on, record and run, playback, tempo, what a parameter row can move and
how long it glides. The patterns are `noctum_core::sequencer`'s. The host is a
type parameter too. `sequencer_tab` draws the transport bar and the editor, and
`sequencer_control_bar` draws the bar alone on another page, with a choice of
pattern. Without a sequencer
the app leaves the tab out, and opens Sound instead if the tab was the saved one.

The panels follow the [Desktop UI Style Guide](desktop-ui.md).

Settings follow the same line. What is about the computer or the window is the
app's and lives in `desktop.json`: audio, MIDI, the MCP server, the theme. In it the
instrument has a MIDI output of its own, with its channel and the input its hardware
sends on, by its folder (`InstrumentInfo::folder`). Everything else lives in that folder.
On the Settings page the app draws its part first; `settings_tab` of the instrument
draws the rest, with the panels and lists of `noctum_desktop_core::settings`.
The layout is described once, in
[Desktop Application](../../guide/apps/desktop.html#where-files-are-kept).

## Adding an instrument today

No trait describes a whole instrument, and no feature selects one, so a second
instrument is a second crate written by hand:

1. Create `noctum-<name>/`, add it to the workspace `members`, and
   depend on `noctum-core` with `default-features = false`. Forward the build
   shape features you want hosts to choose, as `noctum-hesper` does.
2. Define its layer parameters, its global parameters and its patch. Describe
   the parameters in two `noctum_core::param::ParamTable`s, each numbered from 0
   without gaps. Hosts send the shared `noctum_core::ControlMessage`; the
   instrument turns its numbers into its own enums where messages come in. The
   enums and the patch are not shared: `ParamId`, `GlobalParam` and
   `LayerPatch` are Hesper's.
3. Build its voice from `dsp` and the shared `voice` types. Hesper's
   `VoiceDriver` and its wrappers can serve as a pattern but cannot be reused
   as they are.
4. Implement four traits of `noctum_core::voice` for its voice block:
   - `PoolBlock`: `VoicePool` builds the blocks and shares them between layers.
   - `VoiceLanes` and `UnisonLanes`: a `NotePlayer` per layer plays keys and
     sequencer notes on them, with stealing, pedal, glide and unison. A
     monophonic instrument is a unison stack of one voice.
   - `RenderBlock`: `NotePlayer::render` renders a layer one frame at a time,
     `voice::phases` on several threads. Not needed by an instrument whose
     voices borrow memory for every sample, which `RenderBlock` cannot hand
     them: Selkie's engine renders its blocks itself.

   Write its own layer, around a `NotePlayer`, and its own engine. `LayerZones`
   says which layers play, on which keys and with which voices, and `KeyRouter`
   which of them each key and pedal reaches. `SetupFade` hides a change of the
   layers behind a short silence, and `MasterOutput` ends the signal path.
5. Add its MIDI mapping, and a variant in a program module if hosts should
   import its programs.
6. Give the crate a `Makefile` test matrix next to `noctum-hesper/Makefile` and
   a step in `.github/workflows/ci.yml`.
7. Add it to the desktop app: a library `noctum-desktop-<name>` on top of
   `noctum-desktop-core`, and its variants in `noctum-desktop` (see
   [Hosts](#hosts)). Firmware chooses
   instruments its own way: the Mini by a setting
   (`hardware/rpi/firmware/src/instrument.rs`), the Daisy by a binary for each
   (`selkie-micro`).

Steps 2 to 4 are where most of the work is. The next planned step toward
sharing them is to rebuild modulation from parts: each part of a voice
(oscillators, filter, an LFO, an envelope) brings its own modulation inputs
and outputs, instead of the voice holding one list for all of them. A voice
then becomes a set of parts and the routes between them, and Hesper's voice
one such set. That work has not started.
