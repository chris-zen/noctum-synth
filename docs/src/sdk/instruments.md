# SDK: Instruments and Shared Parts

`synth-core` holds two kinds of code: parts any synthesizer could use, and
instruments built from them. The source and its README call the first kind
*generic*; this page calls it *shared*. This page says which is which, how an
instrument module is organised, and what adding a second instrument would
involve.

**One instrument is implemented today: the Prophet Rev2.** The shared set is
what was left after moving everything Rev2-specific into one module. It has
not yet been shaped by a second instrument, so expect it to change when one
arrives.

## The two halves

```text
synth-core/src/
├── math/, dsp/              vectors, oscillators, filters, envelopes, LFOs
├── effects.rs               post-voice effects and their settings (EffectType, EffectParams)
├── arp.rs                   arpeggiator and its settings (ArpMode, ArpParams)
├── pressed_keys.rs          held-key order and KeyMode
├── tempo.rs                 ClockDivision, DEFAULT_TEMPO_BPM
├── step_clock.rs            step clock driven by tempo or MIDI clock
├── voice/                   voice-block size, per-voice note and gate state
├── midi/clock.rs            MIDI clock follower
├── midi/program.rs          glue: a dump is a program of one of the instruments
├── control_clock.rs, rate_adapter.rs, tuning.rs, fixed_index_list.rs, profiling.rs
│
├── prophet_rev2/            the instrument
└── prophet_08/              Prophet '08 program importer (into a Rev2 patch)
```

Two rules keep the halves apart:

- **Naming.** An instrument module is named after the name on the front
  panel, in snake case, without the maker: `prophet_rev2`, `prophet_08`.
- **Dependencies.** Shared code never names an instrument. An instrument may
  use shared code and, when its module documentation says so, another
  instrument.

```text
prophet_08  ──uses──►  prophet_rev2  ──uses──►  shared parts
```

`midi/program.rs` is the one file above the instruments that names several of
them: it tells a Rev2 program dump from a Prophet '08 one for hosts that import
either.

## How an instrument module is organised

`prophet_rev2` is the model. Its names are re-exported flat, so a host writes
`synth_core::prophet_rev2::{SynthEngine, ControlMessage, ParamId, Patch}`.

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
modulation types throughout, and that is why it depends on `prophet_rev2`.

## Cargo features

`engine-analog-rev2` and `engine-measured-rev2` select which source engines
(the oscillator section of a voice) are compiled into `prophet_rev2`; at least
one is required and `engine-all` enables both. They do not select an
instrument. No feature turns an instrument module on or off: `prophet_rev2`
and `prophet_08` are always compiled.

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

`arp`, `pressed_keys`, `step_clock` and `rate_adapter` are private to the
crate; their settings types (`ArpMode`, `ArpParams`, `KeyMode`) are exported
from the crate root.

## What is not shared yet

Moving files did not make everything clean. These remain:

- **Voice pool and note allocation** live in `prophet_rev2/layer.rs`. They are
  generic in spirit but are written against the Rev2 patch, unison modes and
  sequencers.
- **The sequencers** in `prophet_rev2/sequencer/` are generic in spirit apart
  from three ties: a gated track's destination is a Rev2 `ModDestination`,
  sequence messages carry the Rev2 `LayerId`, and slew time uses a Prophet
  time curve.
- **The voice wrappers** in `prophet_rev2/voice/` (filter, amplifier,
  envelopes, LFO) are shared DSP plus a Rev2 parameter mapping.
- **`dsp/filter` tests** use Prophet unit conversions from
  `prophet_rev2::units`. The filter itself does not.
- **`midi/program.rs`** names both Prophets, by design.
- **Shared code that still carries Rev2 decisions** without depending on the
  module: `VOICE_COUNT` is the Rev2's sixteen voices; the effect types,
  arpeggiator modes, key modes, clock divisions and MIDI clock modes were
  written for the Rev2 and follow its panel; `REV2_SHAPE_MOD_CENTER` is
  defined in the oscillator and exported from the crate root; the
  `engine-measured-rev2` feature also gates the shared measured oscillator.

## Adding an instrument today

There is no instrument trait and no instrument-selecting feature, so a second
instrument is a second module written by hand:

1. Create `synth-core/src/<front_panel_name>/` and declare it in `lib.rs`.
2. Define its parameter list, patch and control messages. Nothing is shared
   here: `ParamId`, `LayerPatch` and `ControlMessage` are the Rev2's.
3. Build its voice from `dsp` and the shared `voice` types. The Rev2's
   `VoiceDriver` and its wrappers can serve as a pattern but cannot be reused
   as they are.
4. Write its own layer and engine, or first move the voice pool and note
   allocation out of `prophet_rev2/layer.rs` so both instruments can use them.
5. Add its MIDI mapping, and a variant in `midi/program.rs` if hosts should
   import its programs.
6. Hosts (`synth-app`, the firmware) are written against
   `prophet_rev2::SynthEngine` and would need their own way to choose an
   instrument.

Steps 2 to 4 are where most of the work is. The next planned step toward
sharing them is to rebuild modulation from parts: each part of a voice
(oscillators, filter, an LFO, an envelope) brings its own modulation inputs
and outputs, instead of the voice holding one list for all of them. A voice
then becomes a set of parts and the routes between them, and the Rev2 voice
one such set. That work has not started.
