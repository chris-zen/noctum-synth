# Prophet Rev2: Control and Rendering

This page defines the host contract of the Prophet Rev2 engine. `SynthEngine`,
`ControlMessage`, `GlobalParam`, `ParamId`, `Patch` and the other types named here are in
`synth_prophet::rev2` unless a module is given.

Keep ownership of `SynthEngine` and all calls that mutate or render it on one
audio-processing context. Other threads should pass control events to that
context through the host's queue or lock-free transport. `synth-desktop-prophet-rev2`
demonstrates that pattern with `rtrb`.

## Control messages

`SynthEngine::handle_control` takes three kinds of message. Use the enums below;
each turns into the numbers a message carries.

| Type | What for |
| --- | --- |
| `ControlMessage` | Parameters, modulation, notes and controllers. It is shared by all instruments (`synth_core::control`), so it names parameters, layers, modulation sources and destinations by number. |
| `GlobalParam` | One parameter of the whole Rev2, not of a layer. It is sent as `ControlMessage::SetGlobalParam`. |
| `SequencerMessage` | The Rev2's sequencers, until there is a sequencer that instruments share. |

`Rev2Message` holds any of them, for a host's queue. All of these types are
`Copy`, and a `Rev2Message` is at most 32 bytes.

`ControlMessage`:

| Message | Host responsibility |
| --- | --- |
| `SetParam { target, param, value }` | Update one layer parameter. `param` comes from `ParamId::into()`. `LayerTarget::Edit` resolves against engine-owned edit state; `Explicit(LayerId::A.into())` does not depend on decoder state. The tempo is a parameter like the others, used while no external clock is active. |
| `SetModulation { target, slot, route }` | Replace a whole modulation route. `ModRoute::slot()` gives the slot: 0 to 7 for the free routes, 8 to 12 for those with a fixed source. `route` comes from `ModMatrixSlot::into()`. |
| `SetModulationSource`, `SetModulationDestination`, `SetModulationAmount` | Update one field of a route, as incremental protocols such as NRPN do. `ModulationParam::message()` builds them. A fixed source stays as it is. |
| `SetUnisonChord` | Replace a layer's chord-memory voicing. |
| `SetEditLayer` | Choose the layer that `LayerTarget::Edit` reaches; in Normal mode it is also the one that plays. |
| `SetGlobalParam { param, value }` | Change a global parameter; send a `GlobalParam` instead of building it. |
| `NoteOn` / `NoteOff` / `AllNotesOff` | Send MIDI-style note lifecycle events. Velocity zero is treated as note-off. |
| `PitchBend`, `ModWheel`, `Pressure` | Send normalized performance-source values. |
| `SustainPedal` | Hold released notes while pressed. |
| `ControlChange` | Forward a normalized MIDI controller value. |
| `MidiRealtime` | Deliver timestamped Timing Clock, Start, or Stop input. |

`GlobalParam`:

| Global parameter | Effect |
| --- | --- |
| `LayerMode`, `SplitPoint` | Update the stored layer setup. The other global parameters are not part of the program. |
| `MasterVolume` | Set the output level. |
| `MidiClockMode` | Select the Rev2 clock policy. The core receives Slave/Slave No S/S clock; a host such as `synth-desktop-prophet-rev2` may implement Master output. Slave Thru remains inactive. |
| `ReverbAlgorithm` | Select the reverb that the Reverb effect runs. |
| `FilterType` | Select a filter model and reset its per-voice state. |
| `TwoPoleSelfOscillation`, `FilterOutputSaturation` | Let the filter behave like a Peak's. |
| `FilterOversampling` | Change nonlinear-filter oversampling without rebuilding the stream. |
| `ControlDivisor(n)` | Run modulation once every `n` samples (`1` = sample rate, clamped to `1..=128`). Envelope, LFO, glide, and smoothing times stay in seconds. |
| `SourceEngine`, `BlepMethod`, `MeasuredBank` | Select the source engine and its variant. |

`GLOBAL_PARAMS` describes them as `PARAMS` does the [layer parameters](#parameter-values):
key, label, range or choices. `GlobalParam::from_message` reads one back.

`SequencerMessage`:

| Message | Effect |
| --- | --- |
| `SetSequence`, `ClearSequence` | Edit or clear a layer's sequences. |
| `SetSequencerTransport`, `SetSequencerRunning`, `SequencerRecord` | Drive sequencer playback and recording. |

The engine ignores a message that carries a NaN, or a number the Rev2 does not
have. It also ignores the choice of a filter model or source engine that the
build leaves out. A wrong number inside the range is not noticed, so never write
numbers by hand.

Convenience methods on `SynthEngine` exist for applying a complete `Patch`,
parameter updates, notes, all notes off, pitch bend, mod wheel, pressure,
sustain pedal, and generic control changes. They forward to the same message
handling path. The engine consumes only the generic program representation and
has no dependency on MIDI or device-specific protocols.

`midi::clock::MidiClockStatus` reports configured and effective modes, live state, learned
and effective BPM, transport state, and pulse position. Hosts must timestamp
Timing Clock at receipt using a monotonic microsecond clock. The core derives
tempo at 24 PPQN and advances its clock-loss timer from rendered output frames,
so it remains `no_std` and independent of a platform timer.

## Parameter values

`ParamId` is a compact host address space. Its metadata lives in the
`rev2::PARAMS` table so hosts don't have to restate it. The table's types are
shared by all instruments (`synth_core::param`):

- `ParamId::ALL` lists every parameter in declaration order.
- `ParamId::spec()` returns a `ParamSpec` with:
  - its number, a `ParamIndex`, and a stable snake_case `key` such as
    `filter_cutoff`;
  - a `label` for people, and the key of its panel `group`;
  - the value range and unit (`ParamKind::Continuous`);
  - for toggles and choices, the choice labels in index order (`ParamKind::Choice`);
  - a one-line description.
- `ParamId::from_key()` resolves a key, and `ParamId::from_index()` a number.
  Store keys, not numbers: numbers can change between versions.
- `ParamId::default_value()` reads the value from `LayerPatch::default()`.
- `ParamSpec::clamp()` normalizes an incoming value to the range, snapping
  toggles and choices to whole values.
- Aliases and no-op ids are marked `hidden`.

Text protocols and agents (such as the synth-desktop-prophet-rev2 MCP server) address
parameters by key. The `LayerPatch` conversion helpers stay the authoritative
mapping from stored typed values to message values.

The `rev2::midi` module translates Sequential Rev2 CC and NRPN messages
to this host address space, encodes parameter changes back to NRPN sequences,
maps global clock mode NRPN 4099, and converts Program Edit Buffer SysEx
messages to and from `Patch`. SysEx packing and layer-address conversion remain
at this boundary; the decoder does not own edit-layer state.
The unpacked 2,046-byte Rev2 program image is not indexed by NRPN number: the
codec uses the program-image offset table and reconstructs bipolar or extended
values whose high bit is stored in another parameter byte.
Reusing the codec in each host keeps desktop and embedded behavior consistent.
Stored Program Data decoding additionally returns its bank and program metadata
with the patch so hosts can build libraries without coupling that metadata to
the synthesis engine.

For example, cutoff is expressed in hertz, while `EffectMix` and other blend
amounts are normalized. Boolean fields are interpreted using a `0.5` threshold
where applicable. Indexed fields such as effect and waveform selection use the
corresponding enum index. Avoid inventing a second parameter state model in the
host; retain a complete `Patch` and apply it through the engine's message API
so Layer B, mode, and split point are not lost.

## Audio callback example

```rust,ignore
fn render_callback(
    engine: &mut synth_prophet::rev2::SynthEngine,
    pending: impl Iterator<Item = synth_prophet::rev2::Rev2Message>,
    output: &mut [f32],
    channels: usize,
) {
    for message in pending {
        engine.handle_control(message);
    }
    engine.process_interleaved(output, channels);
}
```

The engine renders samples synchronously; it does not create threads, access
audio devices, allocate host buffers, or poll MIDI. The host controls block
size, device format, scheduling, and the boundary between UI/MIDI and audio.

`active_notes` and `active_voice_count` expose lightweight state suitable for
meters or diagnostic views. They should be read from the same ownership context
as the engine unless the host provides its own safe snapshot mechanism.
