# Prophet Rev2: Control and Rendering

This page defines the host contract of the Prophet Rev2 engine. `SynthEngine`,
`ControlMessage`, `ParamId`, `Patch` and the other types named here are in
`synth_prophet::rev2` unless a module is given.

Keep ownership of `SynthEngine` and all calls that mutate or render it on one
audio-processing context. Other threads should pass control events to that
context through the host's queue or lock-free transport. `synth-desktop-prophet-rev2`
demonstrates that pattern with `rtrb`.

## Control messages

`ControlMessage` is the complete event protocol:

| Message | Host responsibility |
| --- | --- |
| `SetParam { target, param, value }` | Update one layer parameter. `LayerTarget::Edit` resolves against engine-owned edit state; `Explicit(A/B)` does not depend on decoder state. |
| `SetModulation { ... }` | Configure a free or dedicated modulation route. |
| `SetModulationParam { ... }` | Update one source, destination, or amount field of a modulation route. This supports incremental control protocols such as NRPN. |
| `SetUnisonChord` | Replace a layer's chord-memory voicing. |
| `SetTempoBpm` | Set a layer's local tempo, used while no external clock is active. |
| `SetSequence`, `ClearSequence` | Edit or clear a layer's sequences. |
| `SetSequencerTransport`, `SetSequencerRunning`, `SequencerRecord` | Drive sequencer playback and recording. |
| `SetMasterVolume` | Set the device-global output level, which is not stored in the patch. |
| `SetFilterType` | Select a filter model and reset its per-voice state. |
| `SetSourceEngine`, `SetBlepMethod`, `SetMeasuredBank` | Select the source engine and its variant; none is part of patch state. |
| `SetFilterOversampling` | Change nonlinear-filter oversampling without rebuilding the stream. |
| `SetControlDivisor(n)` | Run modulation once every `n` samples (`1` = sample rate, clamped to `1..=16`). Envelope, LFO, glide, and smoothing times stay in seconds. |
| `SetLayerMode`, `SetSplitPoint`, `SetEditLayer` | Update stored topology or edit/audition selection. |
| `NoteOn` / `NoteOff` / `AllNotesOff` | Send MIDI-style note lifecycle events. Velocity zero is treated as note-off. |
| `PitchBend`, `ModWheel`, `Pressure` | Send normalized performance-source values. |
| `SustainPedal` | Hold released notes while pressed. |
| `ControlChange` | Forward a normalized MIDI controller value. |
| `SetMidiClockMode` | Select the device-global Rev2 clock policy. The core receives Slave/Slave No S/S clock; a host such as `synth-desktop-prophet-rev2` may implement Master output. Slave Thru remains inactive. |
| `MidiRealtime` | Deliver timestamped Timing Clock, Start, or Stop input. |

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
    pending: impl Iterator<Item = synth_prophet::rev2::ControlMessage>,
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
