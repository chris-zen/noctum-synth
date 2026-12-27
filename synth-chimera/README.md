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
| [`engine.rs`](src/engine.rs) | `SynthEngine`: `ControlMessage`s and notes in, audio out, around the shared `NotePlayer` (the last key plays; it strikes, or with Legato moves the pitch) |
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
MIDI note with the pitch wheel down, 53 kB at 48 kHz.

## Cost on the Daisy

Cycles per sample at 48 kHz, of 10,000, measured on 2026-12-25 with
`make -C hardware/daisy bench-chimera-micro-1`. The engine took 2.6 kB besides
its delay memory, which may be in SDRAM: that costs less than 1% more.

| | Held note | All macros moving, slowest block |
| --- | --- | --- |
| Noise into string | 731 | 782 |
| Saw into string | 1,113 | 1,277 |
| Noise into modal | 1,010 | 1,794 |
| Saw into modal | 1,285 | 2,183 |
| Both engines changing | | 3,151 |

These cycles are from before phase 4, which gave the modal body 40 modes instead
of 24, the string a second read of its delay memory, and the exciters a treble
boost. Measure them again before relying on them.

## Loudness

The macros change the sound, not the level: a body makes up for how long a burst
is, how long it rings itself, how many modes it has and how far the exciter is
filtered. With a body, notes 24 to 96 with one macro at a time across its range
stay within 20 dB for each pair of engines, struck or held, and within 24 dB for
all of them together (loudest 100 ms, K-weighted). Most of that is what a short,
dull or very low note loses by nature. A damper only takes away: the exciter does
not make up for the shorter ring of a released note. Check it after a change of
an engine or a macro law:

```bash
cargo run --release -p synth-tools --bin chimera_loudness -- --max-spread 25
```

## Engine changes

A voice has two slots for bodies, each with its own delay memory. When the
engine changes under a held note, the two crossfade in 30 ms. When a note
starts on another engine, that engine is heard in full at once, and the old
body fades out alone.

## Playing

| | |
| --- | --- |
| Velocity | Louder over 20 dB; a soft key is also duller, as if Colour were lower |
| Glide | Up to 2 seconds from key to key, at an even speed in semitones |
| Legato | Off: every key strikes. On: a key pressed while another is held moves the pitch without a strike, and only then does it glide |
| Damper | How long a released body rings: 12 seconds at 0, 0.4 by default, 0.05 at 1 |
| Pitch bend | Two semitones either way |
| Strike position | From near the middle with a low Colour to near the end with a high one, for both bodies |

## Not there yet

The other wheels, modulation and MIDI clock messages are ignored.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-chimera
RUST_MIN_STACK=16777216 cargo test --release -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite,serde
cargo build -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite --target thumbv7em-none-eabihf
```
