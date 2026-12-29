# Shared Parts

The parts of `noctum-core`: what any instrument can use today, and what is still
shaped by Hesper. This page calls them *shared*; the source and its READMEs
call them *generic*. For how the crates fit together see the
[Workspace Map](workspace.md); for how to build on them see
[Adding an Instrument](adding-an-instrument.md).

## What is shared today

| Part | Offers | Needs |
| --- | --- | --- |
| `math` | Scalar and SIMD maths, `Vectorised` logical vectors | nothing |
| `dsp` | Oscillators, filter models, envelopes, LFO, exciters and resonators (`dsp::exciter`, `dsp::resonator`) set in hertz and seconds, noise, smoothing, limiter, `MasterOutput` (limiter, volume and the guard before the host), and effect blocks (`dsp::effects`) whose settings are samples, milliseconds, hertz and gains | `math`, `profiling`, `tuning` |
| `arp` | Arpeggiator and its settings | `pressed_keys`, `step_clock`, `tempo` |
| `pressed_keys` | Held keys in press order, key-priority modes | nothing |
| `tempo` | Clock divisions and the default tempo | nothing |
| `step_clock` | Step clock for the arpeggiator and sequencers, from tempo or MIDI clock pulses | `tempo` |
| `sequencer` | Patterns of note rows and parameter rows, the small edits that change them, their playback one frame at a time from tempo, MIDI clock or keys, switching between them, recording keys into them, scales, and how they are written in patch files | `tempo` |
| `voice` | `VOICES_PER_BLOCK`, `VoicesVecF32`, per-voice note, gate and fade state, `VoiceAllocator` over any block that implements `VoiceLanes`, unison stacks on it over blocks that also implement `UnisonLanes`, `VoicePool` and its `VoiceRegion`s over any block that implements `PoolBlock`, `NotePlayer`, which plays a layer's keys, arpeggiator and sequencer notes on its region (key priority, glide, pedal, unison), `LayerZones`, which gives each layer its keys, MIDI channels and voices, `KeyRouter`, which follows the held keys and pedals and says which layers each reaches, `SetupFade`, the short silence in which an engine sets its layers up anew, and the two ways to render blocks that implement `RenderBlock`: `render_blocks` for one frame, `voice::phases` for many frames on several threads | `math`, `dsp`, `fixed_index_list`, `pressed_keys`, `midi` (channels), `control_clock`, `jobs`, `profiling` |
| `control` | What a host sends any instrument: `ControlMessage` for layer and global parameters, modulation, notes and controllers, with numbers instead of an instrument's names | `param`, `voice` (chord memory), `midi` (clock events) |
| `param` | How an instrument numbers and describes its parameters: `ParamIndex`, `ParamSpec` (key, label, group, unit or choices, range) and `ParamTable` with lookups by number and by key | nothing |
| `midi::channel` | `MidiChannel`, and `ChannelSet`, the channels a layer listens to | nothing |
| `midi::clock` | MIDI clock follower and clock modes | nothing |
| `control_clock`, `profiling` | Control-rate divisor, `RenderContext`, stage profiling hooks | nothing |
| `handover` | `Handover`, for large data that a host lends an engine and gets back, such as a program's patterns | nothing |
| `tuning`, `fixed_index_list`, `rate_adapter` | Note-to-Hz, a fixed-capacity index list, half-rate rendering | `math`, `dsp` |

`arp`, `pressed_keys`, `step_clock`, `rate_adapter` and `voice::lanes` are
public so that instrument crates can use them. Their settings types
(`ArpMode`, `ArpParams`, `KeyMode`) are also exported from the crate root.

A hardware front panel is shared too, outside `noctum-core`:
[`noctum-panel`](../../../../noctum-panel/README.md) has navigation, the patch
browser, pages, drawing, the status bar and encoder decoding for the panel crate
of any instrument.

## What is not shared yet

Moving files did not make everything clean. These remain:

- **The layer** lives in `noctum-hesper/src/instrument/layer.rs`. What it
  plays on its voices is shared: `voice::NotePlayer`. What remains is
  Hesper's: its patch and parameters, what it does with its patterns, when the arpeggiator
  takes the keys, and its effects.
- **The engine** in `noctum-hesper/src/instrument/engine.rs` has one or two layers,
  named A and B in the patch and the control messages. The shared voice code
  takes up to 8 layers: each needs a player, a `LayerZone` and at least one
  whole block of the pool. An engine puts `KeyRouter`, `SetupFade`,
  `MasterOutput` and `Handover` together in plain code, and adds its own
  handling of messages and its own render function.
- **Rendering on several threads.** The voice blocks' half is shared
  (`voice::phases`). What plans a period, and runs the effects beside the
  voices, is in `instrument/engine/phases.rs`.
- **The effect blocks' tuning.** Hesper's effect list, knob curves and
  clock sync are in `instrument/effects.rs`, but some blocks still fix values
  Hesper chose: the reverb's delay tunings, the phaser's six stages and
  coefficient-space sweep, the 35 ms delay-time crossfade, and the stored
  sample bound of ±2.
- **The voice wrappers** in `instrument/voice/` (filter, amplifier, envelopes, LFO)
  are shared DSP plus Hesper's parameter mapping.
- **`dsp/filter` tests** write the Prophet cutoff and key-tracking conversions
  as constants, since `noctum-core` cannot call them; a test in `noctum-hesper`
  keeps those constants equal to `instrument::units`.
- **`program.rs`** names both Prophets, by design.
- **Shared code that still carries the Rev2's decisions** without depending on the
  crate: `VOICE_COUNT` defaults to the Rev2's sixteen voices; the arpeggiator modes, key modes, clock divisions and MIDI clock modes were
  written for the Rev2 and follow its panel; `REV2_SHAPE_MOD_CENTER` is
  defined in the oscillator and exported from the crate root; the measured
  oscillator banks are of Prophet and Monologue oscillators.

## Build features

The build shape (`wide-*`, `voice-block-*`, `filter-*`, `fast-math`,
`downsampling`, `oscillator-polyblep`) belongs to `noctum-core`. `noctum-hesper`
forwards each of those features, so a host depends on `noctum-hesper` alone and
chooses them there.
