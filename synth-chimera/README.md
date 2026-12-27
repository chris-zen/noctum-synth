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

Cycles per sample at 48 kHz, of 10,000, measured on a Daisy Seed on 2026-12-26
with `make -C hardware/daisy bench-chimera-micro-1`: one voice, delay memory in
SDRAM, blocks of 32 frames. Each figure is the average over 512 blocks, except
where it says slowest block.

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- |
| Noise, no body | 400 | 417 | 432 | 538 | 4,360 |
| Saw, no body | 718 | 796 | 805 | 877 | 4,366 |
| Noise into string | 902 | 1,194 | 1,294 | 1,398 | 5,273 |
| Saw into string | 1,325 | 1,638 | 1,696 | 1,804 | 5,287 |
| Noise into modal | 1,574 | 3,593 | 3,529 | 3,619 | 5,273 |
| Saw into modal | 1,941 | 3,991 | 3,903 | 4,002 | 5,283 |

With a damped stereo delay and the Micro's reverb (FDN 8) after the voice:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- |
| Noise into string | 2,522 | 2,815 | 2,933 | 3,045 | 6,897 |
| Saw into string | 2,952 | 3,268 | 3,347 | 3,458 | 6,914 |
| Noise into modal | 3,186 | 5,210 | 5,176 | 5,255 | 6,898 |
| Saw into modal | 3,548 | 5,625 | 5,546 | 5,645 | 6,897 |

A change is to every pair with another exciter and another body, with the macros
still and moving. The delay and reverb alone take 1,626. The engine takes 6.7 kB
besides its delay memory; moving that memory to DTCM saves less than 1%. The
worst of all these is 69% of the time there is. The figures leave out USB, MIDI
and the screen.

Notes that start or end between two samples cost the coefficients of one: the
voice computes them when it renders the next sample.

A modal body costs twice as much while its macros move, since every mode's
coefficients are computed again each 32 samples. If modulation needs that back,
keep the mode ratios and their logarithms while Structure stands still.

### Budget for new engines

At most 8,000 cycles for the audio of a block, so that the rest is left for USB,
MIDI, the screen and modulation: 1,700 of them for effects, 6,300 for the voice.
The voice is at its most expensive while both engines change, when two exciters
and two bodies run. So the limits are such that two of each fit, with the modal
body as one of the two bodies:

| Per engine, cycles per sample, slowest block | At most | Today |
| --- | --- | --- |
| Exciter: its case with no body | 900 | saw, 877 |
| Body: what it adds to that | 1,300 | string, 900 |
| Modal body alone may add | 3,200 | 3,200 |

`2 x 900 + 3,200 + 1,300 = 6,300`. A second expensive body would first need a
change of engine to cost less. A body must also fit the delay memory there is
now. An engine is in budget when `bench-chimera` says so on the board, not by a
desktop figure.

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
