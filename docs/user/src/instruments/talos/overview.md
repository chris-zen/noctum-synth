# Talos

Talos is a drum synth with **eight equal voices**. Each plays any of thirteen drum
models, so a kit can have two kicks, eight gongs, or water next to a snare. It runs on
the [desktop](desktop.md).

```text
patterns, pads, MIDI -> 8 voices (model, drive, level, pan) -> Drive -> + -> Level
                              | sends -> Delay, Reverb ----------------^
```

## Models

| Model | Style | Shape goes from … to | Own knobs |
| --- | --- | --- | --- |
| Kick | Analog | Clean to saturated | Punch, Click |
| Snare | Analog | Drum to noise | Bend |
| Clap | Analog | Tight to loose, then to a crowd | Hands, Tail |
| Hat | Analog | Metallic to noise | Spread, Attack |
| Tom | Analog | Round to hollow | Bend, Noise |
| Bell | Analog | Two squares to phase modulation | Interval, Strike |
| Skin | Modal | Struck in the centre to the edge | Bend, Mallet |
| Wires | Modal | Struck in the centre to the edge | Wires, Tightness |
| Bar | Modal | Wood to metal to glass | Position, Mallet |
| Plate | Modal | Small and thin to large and heavy | Bloom, Rattle |
| Drops | Particle | Drips to splash | Density, Scatter |
| Bubbles | Particle | One bubble to boiling | Rise, Scatter |
| Grains | Particle | Fine sand to gravel | Density, Shell |

- **Analog** drums are oscillators and noise. A new hit replaces the one before it.
- **Modal** drums are bodies that ring. A new hit strikes the body as it is, so fast hits
  add up. On a Bar, a softer hit is also a softer mallet.
- **Particle** drums are clouds of small sounds, different at every hit.

## Knobs of a voice

**Tune**, **Decay**, **Color** (dark to bright) and **Shape** mean the same in every
model, and stay when you change it. Up to two more knobs are the model's own. **Drive**
saturates the voice. **Choke** puts voices in one of four groups: a hit cuts off the
others of its group, as a closed hat does an open one.

## Programs

A program is one kit with up to 16 patterns, and the patterns can move the knobs of the
kit. There are eight factory programs, each with a main pattern and a variation: Club,
Dust, Long Eight, Scrap, Skins, Temple, Water, and Wood and Glass.
