# noctum-talos

Talos, a drum synth built on [`noctum-core`](../noctum-core). It has eight equal
voices, and each plays any of thirteen drum models. `#![no_std]`.
*Layer: instruments. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```text
MIDI notes, patterns -> [ Voice: model -> drive -> level, pan ] x 8 -> [ Drive ] -> + -> [ Level ] -> [ Limiter ]
                                         | sends -> [ Delay ], [ Reverb ] ----^
```

In the desktop app it is [`noctum-desktop-talos`](../noctum-desktop-talos).
`noctum-tools`' `talos_render` writes WAV files.

| File | Contents |
| --- | --- |
| [`engine.rs`](src/engine.rs) | `Synth`: hits, control messages and settings in, audio out; choke groups, tempo |
| [`engine/pattern.rs`](src/engine/pattern.rs) | Playing, editing and recording the patterns, and what they move |
| [`effects.rs`](src/effects.rs) | The delay and the reverb that the voices send to |
| [`factory.rs`](src/factory.rs) | `FACTORY_KITS`, eight kits with two patterns each |
| [`program.rs`](src/program.rs) | `Program`, a kit with its patterns; the rows of a new pattern |
| [`preset.rs`](src/preset.rs) | Programs in the [Noctum preset format](../noctum-protocol/README.md): binary, and JSON (feature `json`), which the desktop app keeps as `.talos` files |
| [`param.rs`](src/param.rs) | `ParamId` and `PARAMS`, the parameters of a kit for hosts, and the numbers of those that patterns move |
| [`global_param.rs`](src/global_param.rs) | Master volume and MIDI clock mode, which no program stores |
| [`midi.rs`](src/midi.rs) | What MIDI messages mean, the same for every host |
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
| Clap | Analog | Tight to loose, then to a crowd | Hands, Tail |
| Hat | Analog | Metallic to noise | Spread, Attack |
| Tom | Analog | Round to hollow | Bend, Noise |
| Bell | Analog | Two squares to phase modulation | Interval, Strike |
| Skin | Modal | Struck in the centre to the edge | Bend, Mallet (soft to hard) |
| Wires | Modal | Struck in the centre to the edge | Wires, Tightness (chains to wires) |
| Bar | Modal | Wood to metal to glass | Position, Mallet |
| Plate | Modal | Small and thin to large and heavy | Bloom, Rattle |
| Drops | Particle | Drips to splash | Density, Scatter |
| Bubbles | Particle | One bubble to boiling | Rise, Scatter |
| Grains | Particle | Fine sand to gravel | Density, Shell |

- **Analog** models are oscillators and noise under envelopes. A new hit replaces the
  one before it.
- **Modal** models are a body whose modes ring. A new hit strikes the body as it is,
  and velocity is the force of the blow, which also bends or opens the sound. A softer
  blow on a bar is also a softer mallet.
- **Particle** models let many short sounds go. A new hit adds its own.

A hit takes the knobs of its voice at that moment; level, pan and drive also move what
sounds. A hit chokes the other voices of its choke group: a hand on a body, a fast fade
of the rest.

## Kit and effects

- **Coupling** hangs the bodies of the modal voices on one shared mass by springs
  (`noctum_core::dsp::drum::Coupler`), so that they move each other. Kick, tom and snare
  push that mass when they are hit. The springs add no energy. At 0 it costs nothing;
  above, every modal voice is computed as long as the mass swings.
- **Drive** saturates the drums together. The effects stay clean: they take the drums
  before it.
- **Delay and reverb** stand side by side. Each voice has a send to each, after its level.
  The delay is mono, and goes by the tempo or by seconds. Both cost nothing once their
  sound has died away.
- **Level** is that of the drums with the effects, before the limiter.

Their memory comes from the host: `effects_memory_len` says how much. The default kit sends
nothing. The factory kits are Club, Long Eight, Skins, Water, Scrap, Wood and Glass, Dust
and Temple.

## Patterns

Talos plays the patterns of the shared sequencer (`noctum_core::sequencer`). A program has
one kit; its patterns vary it with parameter rows.

- **Rows.** A new pattern has one row for each voice. The notes of these rows, 36 to 43, are
  internal and have nothing to do with the MIDI notes of the voices.
- **Steps.** Pitch is in semitones from the voice's Tune. A slide moves a modal drum that
  still rings to the new pitch without a blow; other drums are hit. The length of a step
  means nothing.
- **Parameter rows** move the knobs, level, pan, drive or sends of a voice, or the drive,
  level and effects of the kit; a hit starts with the
  values of its step. The kit itself stays as it is.
- **Keys** do not run or transpose patterns.
- **Pads.** `Synth::press` and `release` play one voice, whatever its note is, and are
  recorded as notes are.
- **Recording** writes a played drum into the row of its voice. The host's
  `PatternRecorder` needs `fixed_rows`.

## MIDI

| Message | Effect |
| --- | --- |
| Notes 0 to 15 | Select pattern 1 to 16, at the end of the loop or at once, as the host asks. Just after the first beat the new pattern takes the loop over. One that does not exist does nothing |
| Notes 16 to 127 | Hit the voices that have the note. The default kit has 36 kick, 38 snare, 39 clap, 42 and 46 hats, 41 skin, 49 plate, 80 drops |
| CC 7 | Master volume |
| CC 70 to 77 | Levels of voices 1 to 8, unless the host maps them otherwise |
| CC 120, 123 | Stop the patterns; 120 also cuts off all sound |
| Clock, Start, Continue, Stop | Tempo and transport, in the modes that follow them |

Program Change is left to the host, as it loads a program.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-talos
make test-talos-matrix
```

The engine is large and stands on the stack in tests, so they need `RUST_MIN_STACK`.
