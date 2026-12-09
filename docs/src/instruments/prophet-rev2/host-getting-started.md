# SDK: Getting Started

`synth-core` and `synth-prophet` are the portable Rust sound-engine libraries.
They are `#![no_std]` and keep DSP, patch state, voice allocation, modulation, and rendering independent
of desktop UI, device enumeration, file storage, or MIDI backends. A host can
therefore use it in a desktop app, plugin wrapper, embedded runtime, or other
audio environment.

`synth-core` holds the shared parts (maths, DSP, effects) and no instrument.
`synth-prophet` holds the Prophet Rev2, in its `rev2` module. Everything a host
needs to play it is exported from that module; see
[Instruments and Shared Parts](../../sdk/instruments.md) for the split. A host depends on
`synth-prophet` and chooses the build shape through its features.

The host-facing entry point is `synth_prophet::rev2::SynthEngine`. Construct it at the
audio sample rate, submit control messages, and render into a buffer from the
audio thread.

## Minimal host

```rust,ignore
use synth_prophet::rev2::{FilterParam, ParamId, SynthEngine};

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

All of these are in `synth_prophet::rev2`, except `FilterOversampling`,
which is in `synth_core::dsp`.

| Type | Role |
| --- | --- |
| `SynthEngine` | Owns voices, effects, master volume, and rendering. |
| `ControlMessage` | Host-to-engine protocol for notes, parameters, modulation, performance data, and filter quality. |
| `ParamId` | Address of one continuous or indexed synth setting: the module, the instance where there are several, and the parameter, as in `ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate)`. |
| `LayerPatch` | One layer's serializable sound parameters, including modulation and effects. |
| `Patch` | Complete two-layer patch, including mode and split point. |
| `ModRoute`, `ModSource`, `ModDestination` | Modulation routing model. |
| `FilterOversampling` | Nonlinear-filter quality policy. |

## Applying a program

`Patch` is the complete load/save and SysEx boundary. Apply it atomically, then
use targeted control messages for live edits:

```rust,ignore
use synth_prophet::rev2::{
    ControlMessage, FilterParam, LayerId, LayerTarget, ParamId, Patch, SynthEngine,
};

fn load_and_edit(engine: &mut SynthEngine, patch: &Patch) {
    engine.apply_patch(patch);
    engine.handle_control(ControlMessage::SetParam {
        target: LayerTarget::Explicit(LayerId::B),
        param: ParamId::Filter(FilterParam::Cutoff),
        value: 2_000.0,
    });
}
```

When the optional `serde` feature is enabled, both `LayerPatch` and `Patch` can
participate in a host's chosen serialization workflow. The SDK does not
prescribe a filesystem, configuration format, UI toolkit, audio library, or
MIDI library.
