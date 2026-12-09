# SDK: Instruments and Shared Parts

The Rust workspace holds two kinds of crate: `synth-core`, with parts any
synthesizer could use, and instrument crates built from them. This page calls
the first kind *shared*; the source and its READMEs call it *generic*. It says
which is which, how an instrument crate is organised, and what adding a second
instrument involves.

**One instrument crate exists today: `synth-prophet`**, with the Prophet Rev2
and a Prophet '08 program importer. The shared set is what was left after
moving everything Prophet-specific into that crate. It has not yet been shaped
by a second instrument, so expect it to change when one arrives.

## The two kinds of crate

```text
synth-core/src/                  shared; names no instrument
├── math/, dsp/                  vectors, oscillators, filters, envelopes, LFOs
├── effects.rs                   post-voice effects and their settings (EffectType, EffectParams)
├── arp.rs                       arpeggiator and its settings (ArpMode, ArpParams)
├── pressed_keys.rs              held-key order and KeyMode
├── tempo.rs                     ClockDivision, DEFAULT_TEMPO_BPM
├── step_clock.rs                step clock driven by tempo or MIDI clock
├── voice/                       voice-block size, per-voice note and gate state
├── midi/clock.rs                MIDI clock follower
└── control_clock.rs, rate_adapter.rs, tuning.rs, fixed_index_list.rs, profiling.rs

synth-prophet/src/               depends on synth-core
├── rev2/                        the Prophet Rev2
├── prophet_08/                  Prophet '08 program importer (into a Rev2 patch)
└── program.rs                   glue: a dump is a program of one of the two
```

Two rules keep them apart:

- **Naming.** An instrument crate is named after the name on the front panel,
  without the maker: `synth-prophet`. Its modules are named the same way, in
  snake case: `rev2`, `prophet_08`.
- **Dependencies.** Shared code never names an instrument, and Cargo enforces
  it: `synth-core` cannot depend on `synth-prophet`, so it could not name it if
  it tried. An instrument may use shared code and, when its module
  documentation says so, another instrument in the same crate.

```text
prophet_08  ──uses──►  rev2  ──uses──►  synth-core
```

`program.rs` is the one file that names several instruments: it tells a Rev2
program dump from a Prophet '08 one for hosts that import either.

## How an instrument crate is organised

`synth-prophet::rev2` is the model. Its names are re-exported flat, so a host
writes `synth_prophet::rev2::{SynthEngine, ControlMessage, ParamId, Patch}`.

| File | Contents |
| --- | --- |
| `param_id.rs`, `param_spec.rs` | The parameter list: `ParamId` and each parameter's key, range, unit and description. |
| `patch.rs`, `program.rs` | `LayerPatch` (one layer's sound) and `Patch` (two layers, mode, split point); modulation sources, destinations and matrix. |
| `patch_storage.rs` | Compact, versioned patch record for non-volatile program storage. |
| `units.rs` | Conversions between Prophet panel values and engine units (cutoff, envelope times), and SysEx packing. |
| `midi/` | CC and NRPN decoding and encoding, program SysEx to and from `Patch`. |
| `sequencer/` | Gated and polyphonic sequencers, their recorder and data model. |
| `voice/` | The voice chain: `VoiceDriver`, `VoiceBlock`, modulation, the source engines, and the filter, amplifier, pan, envelope and LFO wrappers. |
| `layer.rs` | `LayerEngine`: voice pool, note allocation, unison, arpeggiator and sequencer hookup for one layer. |
| `control.rs` | `ControlMessage`, the host-to-engine protocol. |
| `engine.rs` | `SynthEngine`: layers, effects memory, MIDI clock, limiter, rendering. |

`prophet_08` contains only `midi/`. It is not an instrument: it decodes a
Prophet '08 program dump into a Rev2 `Patch`, using Rev2 parameter and
modulation types throughout, and that is why it depends on `rev2`.

## Cargo features

`engine-analog-rev2` and `engine-measured-rev2` are features of `synth-prophet`.
They select which source engines (the oscillator section of a voice) are
compiled into `rev2`; at least one is required and `engine-all` enables both.
`engine-measured-rev2` turns on `synth-core`'s `measured-oscillator`, which
compiles the shared measured oscillator banks. They do not select an
instrument: `rev2` and `prophet_08` are always compiled.

The build shape (`wide-*`, `voice-block-*`, `filter-*`, `fast-math`,
`downsampling`, `oscillator-polyblep`) belongs to `synth-core`. `synth-prophet`
forwards each of those features, so a host depends on `synth-prophet` alone and
chooses them there.

## Hosts

The desktop app follows the same split. A host is shared; a front end is per
instrument.

```text
synth-desktop-core/src/          shared; names no instrument
├── audio.rs, midi.rs            devices, streams, ports, MIDI clock
├── analysis/, viewport.rs       oscilloscope, spectrum, VU meter, windows
├── config.rs                    config root, desktop settings, MIDI settings type
└── mcp/                         MCP transport, note names, analysis types

synth-desktop-prophet-rev2/src/  depends on synth-desktop-core and synth-prophet
├── audio_render.rs, engine.rs   the Rev2 engine as the render closure
├── midi/, mcp/                  Rev2 MIDI handling, Rev2 MCP tools
└── ui/, patch_store.rs          panels, Settings page, patches
```

`synth-desktop-core` cannot depend on `synth-prophet`, so it cannot name the
Rev2 either. It runs the instrument's code through closures: a render closure
for the audio thread, a handler per MIDI input port, and an rmcp service for
the tools. A second instrument gets its own app crate, `synth-desktop-<name>`,
which reuses the host as it is and brings its own panels.

Settings follow the same line. Audio devices and theme are the same for every
instrument and live in `desktop.json`. MIDI choices, window layout and engine
choices belong to one instrument and live in a folder named after it, such as
`prophet-rev2/`.

## What is shared today

| Part | Offers | Needs |
| --- | --- | --- |
| `math` | Scalar and SIMD maths, `Vectorised` logical vectors | nothing |
| `dsp` | Oscillators, filter models, envelopes, LFO, noise, smoothing, limiter | `math`, `profiling`, `tuning` |
| `effects` | Post-voice effects, one at a time out of thirteen types, and their settings | `dsp`, `math`, `profiling`, `tempo`, `tuning` |
| `arp` | Arpeggiator and its settings | `pressed_keys`, `step_clock`, `tempo` |
| `pressed_keys` | Held keys in press order, key-priority modes | nothing |
| `tempo` | Clock divisions and the default tempo | nothing |
| `step_clock` | Step clock for the arpeggiator and sequencers, from tempo or MIDI clock pulses | `tempo` |
| `voice` | `VOICES_PER_BLOCK`, `VoicesVecF32`, per-voice note, gate and fade state | `math`, `dsp` |
| `midi::clock` | MIDI clock follower and clock modes | nothing |
| `control_clock`, `profiling` | Control-rate divisor, `RenderContext`, stage profiling hooks | nothing |
| `tuning`, `fixed_index_list`, `rate_adapter` | Note-to-Hz, a fixed-capacity index list, half-rate rendering | `math`, `dsp` |

`arp`, `pressed_keys`, `step_clock`, `rate_adapter` and `voice::lanes` are
public so that instrument crates can use them. Their settings types
(`ArpMode`, `ArpParams`, `KeyMode`) are also exported from the crate root.

## What is not shared yet

Moving files did not make everything clean. These remain:

- **Voice pool and note allocation** live in `synth-prophet/src/rev2/layer.rs`.
  They are generic in spirit but are written against the Rev2 patch, unison
  modes and sequencers.
- **The sequencers** in `rev2/sequencer/` are generic in spirit apart from
  three ties: a gated track's destination is a Rev2 `ModDestination`, sequence
  messages carry the Rev2 `LayerId`, and slew time uses a Prophet time curve.
- **The voice wrappers** in `rev2/voice/` (filter, amplifier, envelopes, LFO)
  are shared DSP plus a Rev2 parameter mapping.
- **`dsp/filter` tests** write the Prophet cutoff and key-tracking conversions
  as constants, since `synth-core` cannot call them; a test in `synth-prophet`
  keeps those constants equal to `rev2::units`.
- **`program.rs`** names both Prophets, by design.
- **Shared code that still carries Rev2 decisions** without depending on the
  crate: `VOICE_COUNT` is the Rev2's sixteen voices; the effect types,
  arpeggiator modes, key modes, clock divisions and MIDI clock modes were
  written for the Rev2 and follow its panel; `REV2_SHAPE_MOD_CENTER` is
  defined in the oscillator and exported from the crate root; the measured
  oscillator banks are of Prophet and Monologue oscillators.

## Adding an instrument today

There is no instrument trait and no instrument-selecting feature, so a second
instrument is a second crate written by hand:

1. Create `synth-<front_panel_name>/`, add it to the workspace `members`, and
   depend on `synth-core` with `default-features = false`. Forward the build
   shape features you want hosts to choose, as `synth-prophet` does.
2. Define its parameter list, patch and control messages. Nothing is shared
   here: `ParamId`, `LayerPatch` and `ControlMessage` are the Rev2's.
3. Build its voice from `dsp` and the shared `voice` types. The Rev2's
   `VoiceDriver` and its wrappers can serve as a pattern but cannot be reused
   as they are.
4. Write its own layer and engine, or first move the voice pool and note
   allocation out of `rev2/layer.rs` so both instruments can use them.
5. Add its MIDI mapping, and a variant in a program module if hosts should
   import its programs.
6. Give the crate a `Makefile` test matrix next to `synth-prophet/Makefile` and
   a step in `.github/workflows/ci.yml`.
7. Give it a desktop app, `synth-desktop-<name>`, on top of
   `synth-desktop-core` (see [Hosts](#hosts)). The firmware is written against
   `synth_prophet::rev2::SynthEngine` and would need its own way to choose an
   instrument.

Steps 2 to 4 are where most of the work is. The next planned step toward
sharing them is to rebuild modulation from parts: each part of a voice
(oscillators, filter, an LFO, an envelope) brings its own modulation inputs
and outputs, instead of the voice holding one list for all of them. A voice
then becomes a set of parts and the routes between them, and the Rev2 voice
one such set. That work has not started.
