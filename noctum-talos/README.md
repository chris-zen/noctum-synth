# noctum-talos

Talos, a drum synth built on [`noctum-core`](../noctum-core). It has eight equal
voices, and each plays any of thirteen drum models. `#![no_std]`.
*Layer: instruments. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```text
hit -> [ Voice: model -> drive -> level, pan ] x 8 -> [ Limiter ]
```

It is being built: there is no sequencer, MIDI, effects or coupling between voices
yet, and it is not in the desktop app. `noctum-tools`' `talos_render` writes WAV files.

| File | Contents |
| --- | --- |
| [`engine.rs`](src/engine.rs) | `Synth`: hits and settings in, audio out; choke groups |
| [`kit.rs`](src/kit.rs) | `Kit`, the settings of the voices, and the default one |
| [`model.rs`](src/model.rs) | `Model`, the drums, and `Knobs` |
| [`laws.rs`](src/laws.rs) | What the knobs and the velocity mean in hertz and seconds, and the level of each model |
| [`voice.rs`](src/voice.rs) | One voice: what a new hit, a choke and a change of model do to what sounds |
| [`sound.rs`](src/sound.rs) | `FACTORY_SOUNDS`, three for each model; the first is its default |

The drums are in `noctum_core::dsp::drum`.

## Models

Every model has the knobs Tune, Decay, Color (dark to bright), Shape and two of its
own. All go from 0 to 1.

| Model | Style | Shape | Own knobs |
| --- | --- | --- | --- |
| Kick | Analog | Clean to saturated | Punch (pitch drop), Click |
| Snare | Analog | Drum to noise | Snap, Bend |
| Clap | Analog | Tight to loose | Hands, Tail |
| Hat | Analog | Metallic to noise | Spread, Attack |
| Tom | Analog | Round to hollow | Bend, Noise |
| Bell | Analog | Two squares to phase modulation | Interval, Strike |
| Skin | Modal | Struck in the centre to the edge | Bend, Mallet (soft to hard) |
| Wires | Modal | Struck in the centre to the edge | Wires, Tightness |
| Bar | Modal | Wood to metal to glass | Position, Mallet |
| Plate | Modal | Small and thin to large and heavy | Bloom, Rattle |
| Drops | Particle | Drips to splash | Density, Scatter |
| Bubbles | Particle | One bubble to boiling | Rise, Scatter |
| Grains | Particle | Fine sand to gravel | Density, Shell |

- **Analog** models are oscillators and noise under envelopes. A new hit replaces the
  one before it.
- **Modal** models are a body whose modes ring. A new hit strikes the body as it is,
  and velocity is the force of the blow, which also bends or opens the sound.
- **Particle** models let many short sounds go. A new hit adds its own.

A hit takes the knobs of its voice at that moment; level, pan and drive also move what
sounds. A hit chokes the other voices of its choke group: a hand on a body, a fast fade
of the rest.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-talos
make test-talos-matrix
```

The engine is large and stands on the stack in tests, so they need `RUST_MIN_STACK`.
