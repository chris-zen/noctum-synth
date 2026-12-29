# Prophet Rev2: Getting Started

The Rev2 is the `rev2` module of `noctum-hesper`, which is built on
`noctum-core` (see the [Workspace Map](../../sdk/workspace.md)). Both are
`#![no_std]` and keep DSP, patch state, voice allocation, modulation, and
rendering independent of desktop UI, device enumeration, file storage, or MIDI
backends, so a host can be a desktop app, plugin wrapper, embedded runtime, or
other audio environment. Everything a host needs to play the Rev2 is exported
from that module. A host depends on `noctum-hesper` and chooses the build shape
through its features.

The host-facing entry point is `noctum_hesper::instrument::SynthEngine`. Construct it at the
audio sample rate, submit control messages, and render into a buffer from the
audio thread.

## Minimal host

```rust,ignore
use noctum_hesper::instrument::{FilterParam, ParamId, SynthEngine};

let mut engine = SynthEngine::new(48_000.0);
engine.set_param(ParamId::Filter(FilterParam::Cutoff), 4_000.0);
engine.note_on(60, 0.9);

let mut stereo = [0.0_f32; 256 * 2];
engine.process_interleaved(&mut stereo, 2);
```

`process_interleaved` accepts an interleaved buffer and a channel count. A
single channel receives a mono sum; for two or more channels, left is written
to even channels and right to odd channels. The engine expects an audio buffer
whose length is a whole number of frames; any incomplete tail is ignored.

## Main SDK types

All of these are in `noctum_hesper::instrument`, except `FilterOversampling`,
which is in `noctum_core::dsp`.

| Type | Role |
| --- | --- |
| `SynthEngine` | Owns voices, effects, master volume, and rendering. |
| `ControlMessage` | Host-to-engine protocol for notes, parameters, modulation and performance data, shared by all instruments. |
| `GlobalParam` | One parameter of the whole instrument, such as the master volume, the layer mode or the filter model. |
| `ParamId` | Address of one continuous or indexed synth setting: the module, the instance where there are several, and the parameter, as in `ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate)`. |
| `LayerPatch` | One layer's serializable sound parameters, including modulation and effects. |
| `Patch` | Complete two-layer patch, including mode and split point. |
| `ProgramPatterns` | The sequencer patterns of both layers, in memory of the host. |
| `StoredProgram` | A `Patch` with the sequences of a real Rev2: what SysEx and the patch record hold. |
| `ModRoute`, `ModSource`, `ModDestination` | Modulation routing model. |
| `FilterOversampling` | Nonlinear-filter quality policy. |

## Applying a program

`Patch` is everything but the [patterns](host-control-and-rendering.md#programs-with-patterns). Apply it atomically, then
use targeted control messages for live edits:

```rust,ignore
use noctum_hesper::instrument::{
    ControlMessage, FilterParam, LayerId, LayerTarget, ParamId, Patch, SynthEngine,
};

fn load_and_edit(engine: &mut SynthEngine, patch: &Patch) {
    engine.apply_patch(patch);
    engine.handle_control(ControlMessage::SetParam {
        target: LayerTarget::Explicit(LayerId::B.into()),
        param: ParamId::Filter(FilterParam::Cutoff).into(),
        value: 2_000.0,
    });
}
```

When the optional `serde` feature is enabled, both `LayerPatch` and `Patch` can
participate in a host's chosen serialization workflow. The SDK does not
prescribe a filesystem, configuration format, UI toolkit, audio library, or
MIDI library.
