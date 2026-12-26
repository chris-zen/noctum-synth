# synth-chimera

Chimera (a working name), a mono synth built on [`synth-core`](../synth-core).
One engine makes an excitation, a second one resonates it, and both can be
swapped. `#![no_std]`.
*Layer: instruments. See the [workspace map](../docs/src/sdk/workspace.md).*

```text
[ Exciter ] -> [ Body ] -> [ Amp ]
```

[`synth-desktop-chimera`](../synth-desktop-chimera) is its desktop app.
`synth-tools`' `chimera_render` writes WAV demos.

| File | Contents |
| --- | --- |
| [`engine.rs`](src/engine.rs) | `SynthEngine`: `ControlMessage`s and notes in, audio out, around the shared `NotePlayer` (last key plays, every key strikes) |
| [`param.rs`](src/param.rs), [`global_param.rs`](src/global_param.rs) | `ParamId` and `PARAMS`, the parameters of a patch; `GlobalParam` and `GLOBAL_PARAMS`, those of the instrument |
| [`patch.rs`](src/patch.rs) | `Patch`, and `PatchFile`, its versioned file form (feature `serde`) |
| [`macros.rs`](src/macros.rs) | What the 0 to 1 of a knob means in hertz and seconds, and its smoothing |
| [`voice/`](src/voice) | The scalar voice: exciter and body sections, engine changes, silence detection |

The engines are in `synth_core::dsp::exciter` (saw, noise) and
`synth_core::dsp::resonator` (string, modal). They take hertz and seconds and
sound alike at every sample rate.

## Memory

Nothing allocates. The host gives the engine its delay memory,
`delay_memory_len(sample_rate)` samples: room for two bodies tuned to the lowest
MIDI note, 48 kB at 48 kHz.

## Cost on the Daisy

Cycles per sample at 48 kHz, of 10,000, measured on 2026-12-25 with
`make -C hardware/daisy bench-chimera-micro-1`. The engine takes 2.6 kB besides
its delay memory, which may be in SDRAM: that costs less than 1% more.

| | Held note | All macros moving, slowest block |
| --- | --- | --- |
| Noise into string | 731 | 782 |
| Saw into string | 1,113 | 1,277 |
| Noise into modal | 1,010 | 1,794 |
| Saw into modal | 1,285 | 2,183 |
| Both engines changing | | 3,151 |

## Engine changes

A voice has two slots for bodies, each with its own delay memory. When the
engine changes under a held note, the two crossfade in 30 ms. When a note
starts on another engine, that engine is heard in full at once, and the old
body fades out alone.

## Not there yet

Pitch bend, glide, wheels, modulation and MIDI clock messages are ignored.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-chimera
RUST_MIN_STACK=16777216 cargo test --release -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite,serde
cargo build -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite --target thumbv7em-none-eabihf
```
