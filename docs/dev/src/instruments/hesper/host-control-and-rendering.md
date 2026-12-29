# Prophet Rev2: Control and Rendering

This page defines the host contract of the Prophet Rev2 engine. `SynthEngine`,
`ControlMessage`, `GlobalParam`, `ParamId`, `Patch` and the other types named here are in
`noctum_hesper::instrument` unless a module is given.

Keep ownership of `SynthEngine` and all calls that mutate or render it on one
audio-processing context. Other threads should pass control events to that
context through the host's queue or lock-free transport. `noctum-desktop-hesper`
demonstrates that pattern with `rtrb`.

## Control messages

`SynthEngine::handle_control` takes a `ControlMessage`, or what turns into one. Use
the enums below; each turns into the numbers a message carries.

| Type | What for |
| --- | --- |
| `ControlMessage` | Parameters, modulation, notes and controllers. It is shared by all instruments (`noctum_core::control`), so it names parameters, layers, modulation sources and destinations by number. |
| `GlobalParam` | One parameter of the whole Rev2, not of a layer. It is sent as `ControlMessage::SetGlobalParam`. |

Both are `Copy`, and a `ControlMessage`, which is what a host's queue holds, is at
most 24 bytes.

`ControlMessage`:

| Message | Host responsibility |
| --- | --- |
| `SetParam { target, param, value }` | Update one layer parameter. `param` comes from `ParamId::into()`. `LayerTarget::Edit` resolves against engine-owned edit state; `Explicit(LayerId::A.into())` does not depend on decoder state. The tempo is a parameter like the others, used while no external clock is active. |
| `SetModulation { target, slot, route }` | Replace a whole modulation route. `ModRoute::slot()` gives the slot: 0 to 7 for the free routes, 8 to 12 for those with a fixed source. `route` comes from `ModMatrixSlot::into()`. |
| `SetModulationSource`, `SetModulationDestination`, `SetModulationAmount` | Update one field of a route, as incremental protocols such as NRPN do. `ModulationParam::message()` builds them. A fixed source stays as it is. |
| `SetUnisonChord` | Replace a layer's chord-memory voicing. |
| `EditPattern { target, edit }` | Change a layer's [patterns](../../../guide/instruments/hesper/sequencers.html#patterns) while they play. A `BankEdit` selects, inserts, duplicates or removes one, or has a `PatternEdit` for one: set one step, set, insert or remove one row, or set the loop, what keys do, or the scale. `PatternBank::edits_to` lists the edits between two sets of patterns. |
| `RunSequencer { target, command }` | Start, continue or stop the layer's pattern. `SynthEngine::pattern_position` and `sequencer_running` tell what it does. |
| `RecordPattern { target, recording }` | Start or stop the recording of a layer's keys, see below. |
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
| `MidiClockMode` | Select the Rev2 clock policy. The core receives Slave/Slave No S/S clock; a host such as `noctum-desktop-hesper` may implement Master output. Slave Thru remains inactive. |
| `ReverbAlgorithm` | Select the reverb that the Reverb effect runs. |
| `FilterType` | Select a filter model and reset its per-voice state. |
| `TwoPoleSelfOscillation`, `FilterOutputSaturation` | Let the filter behave like a Peak's. |
| `FilterOversampling` | Change nonlinear-filter oversampling without rebuilding the stream. |
| `ControlDivisor(n)` | Run modulation once every `n` samples (`1` = sample rate, clamped to `1..=128`). Envelope, LFO, glide, and smoothing times stay in seconds. |
| `SourceEngine`, `BlepMethod`, `MeasuredBank` | Select the source engine and its variant. |

`GLOBAL_PARAMS` describes them as `PARAMS` does the [layer parameters](#parameter-values):
key, label, range or choices. `GlobalParam::from_message` reads one back.

While a layer records, the host calls
`pop_recorded_key` after every render, hands the keys to a `PatternRecorder` next to its
own copy of the patterns, and sends the edits that come out as `EditPattern`. See
[Recording notes](../../../guide/instruments/hesper/sequencers.html#recording-notes).

The engine ignores a message that carries a NaN, or a number the Rev2 does not
have. It also ignores the choice of a filter model or source engine that the
build leaves out. A wrong number inside the range is not noticed, so never write
numbers by hand.

Convenience methods on `SynthEngine` exist for applying a complete `Patch`,
parameter updates, notes, all notes off, pitch bend, mod wheel, pressure,
sustain pedal, and generic control changes. They forward to the same message
handling path. The engine consumes only the generic program representation and
has no dependency on MIDI or device-specific protocols.

### Programs with patterns

`apply_patch_with_patterns` and `change_program_with_patterns` load a `Patch`
together with its `ProgramPatterns`, the [patterns](../../../guide/instruments/hesper/sequencers.html#patterns) of
both layers. `apply_patch` and `change_program` load a program without any.

`Program` is a patch with its patterns, and `StoredProgram` a patch with the
[sequences of a Rev2](../../../guide/instruments/hesper/sequencers.html#rev2-sequences), as SysEx and the patch record
have them. `StoredProgram::write_patterns` fills a `ProgramPatterns`, and
`Program::to_stored` goes back and says which layers' patterns do not fit.

The host owns the memory. The type parameter `Patterns` of
`SynthEngineWithMemory` is what it hands over: by default a
`&'static mut ProgramPatterns`, on the desktop a `Box`. The engine only moves that
reference, so loading a program never copies a pattern or builds one on the stack.

- Prepare the patterns outside the audio code. `ProgramPatterns::init_in_place`
  sets up uninitialised memory, such as SDRAM, without a copy on the stack.
  `validate` brings every step into range. With `large-patterns` the patterns are
  in a `Vec`: call `reserve` so that adding one never allocates in the audio code.
- While a program change fades out, the previous patterns keep playing. The new
  ones take over when the output is silent.
- `take_used_patterns` returns patterns that the engine no longer needs. Call it
  after every program change and every render, until it returns `None`, and use
  that memory for a later program or free it outside the audio code.

A host that changes programs needs three `ProgramPatterns`: one that plays, one
that fades in, and one to prepare the next program in.

### A program for one layer

`change_layer_program(layer, patch, patterns)` loads layer A of a program into `layer`.
The other layer plays on as if nothing had happened, and the keyboard mode, split point
and edited layer stay. There is no fade. A started sequencer carries on in `layer`
from the first step.

`patterns` holds the program's patterns, of which only layer A's are used. The engine
swaps them with those that `layer` had, so `take_used_patterns` returns the same
`ProgramPatterns` right after the call. If the program that plays has no patterns at all,
the engine keeps `patterns` instead, and empties the other layer's: with
`large-patterns`, call `patterns.layer_b.clear()` beforehand, so that this frees no
memory in the audio code.

The engine has room for two used `ProgramPatterns`, so collect them after every load.

### Bank Select and Program Change

`midi::ProgramChanges` tells a host what to load. `bank_select` takes CC 0 and CC 32, and
`program_change` returns the bank, the program and a `ProgramTarget`:

- `Whole`, without Multi Mode: load the program with `change_program_with_patterns`.
- `Layer(layer)`, in Multi Mode: load its layer A with `change_layer_program`.
- It returns `None` for a channel that plays no layer.

In Multi Mode each channel has its own bank. Both functions take the current `MultiMode`, as
the setting belongs to the host. A host without Multi Mode can use `midi::ProgramSelection`,
the bank selection alone, as the Micro does.

`midi::clock::MidiClockStatus` reports configured and effective modes, live state, learned
and effective BPM, transport state, and pulse position. Hosts must timestamp
Timing Clock at receipt using a monotonic microsecond clock. The core derives
tempo at 24 PPQN and advances its clock-loss timer from rendered output frames,
so it remains `no_std` and independent of a platform timer.

## Parameter values

`ParamId` is a compact host address space. Its metadata lives in the
`rev2::PARAMS` table so hosts don't have to restate it. The table's types are
shared by all instruments (`noctum_core::param`):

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

Text protocols and agents (such as the MCP server of the desktop app) address
parameters by key. The `LayerPatch` conversion helpers stay the authoritative
mapping from stored typed values to message values.

The `rev2::midi` module translates Sequential Rev2 CC and NRPN messages
to this host address space, encodes parameter changes back to NRPN sequences,
maps global clock mode NRPN 4099, and converts Program Edit Buffer SysEx
messages to and from `StoredProgram`. SysEx packing and layer-address conversion remain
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
host; retain a complete `Program` and apply it through the engine's message API
so Layer B, mode, and split point are not lost.

## Audio callback example

```rust,ignore
fn render_callback(
    engine: &mut noctum_hesper::instrument::SynthEngine,
    pending: impl Iterator<Item = noctum_hesper::instrument::ControlMessage>,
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
