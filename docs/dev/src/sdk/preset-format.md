# Preset Format

The bytes of a Noctum program, for someone who writes an editor or a
converter. The code is
[`noctum-protocol`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-protocol);
what each position of a sound means is in [Parameter Lists](parameter-lists.md).

The desktop app and the Mini keep programs on disk in a JSON form of the same
program. The bytes described here are what travels over the
[MIDI link](midi-protocol.md). The Micro still keeps records of its own.

## Layout

```text
"NCTM" · format u8 = 1 · object u8 = 1 (a program)
records: tag u8 · length varint · message
the last record: End
```

- The tag is `kind << 3 | 2`, the length a protobuf varint, and the message a
  Protocol Buffers message of [the schema](#schema). So everything after the six
  bytes of the prefix also parses as one `File` message.
- A record is at most 2048 bytes long.

| Kind | Record |
| --- | --- |
| 1 | `Header`, first and once |
| 2 | `Layer` |
| 3 | `Pattern`, after its layer |
| 4 | `Row`, after its pattern |
| 15 | `End`, last |

`End.crc` is the CRC-32 (as zlib's) of every byte of the program before the
`End` record, the prefix included.

## Rules for readers and writers

- `format` changes only when an older reader would play a program wrong. Refuse
  a newer one.
- `Header.instrument` is 1 for Hesper, 2 for Selkie, 3 for Talos.
  `Header.revision` is that of the instrument's parameter list, now 1; refuse a
  newer one.
- A value is a 32-bit float in the units of its parameter. A choice is its
  index, a switch 0 or 1.
- A list of values may be shorter than the instrument's: the rest are as in the
  init program. Lists only grow at their ends.
- Skip fields and record kinds that you do not know.
- An editor that left anything out of a program it read, such as a value past
  the end of its list, must not save over that program.

## Layers

`Common` is what every instrument's layer has:

| Field | Meaning |
| --- | --- |
| `name` | up to 32 bytes |
| `enabled` | whether it plays |
| `key_low`, `key_high` | its keys, inclusive; low above high is no key |
| `transpose` | semitones |
| `channel` | 0 the device's, 1–16; 17 and 18 are kept for MPE's lower and upper zones, which nothing plays yet |
| `voices` | 0 an equal share; nothing sets another yet |
| `volume` | 0 to 1 |
| `pan` | −1 left to 1 right |

`Layer.mpe` and `Layer.assets` are defined for later; no instrument reads them.

### Hesper

One or two layers, `A` then `B`. The keyboard mode is in their keys:

| Mode | Layer A | Layer B |
| --- | --- | --- |
| Normal | all keys | not enabled |
| Stack | all keys | all keys |
| Split at key *s* | 0 to *s* − 1 (none if *s* is 0) | *s* to 127 |

`Hesper.split_point` keeps a split point that the keys do not show, outside
Split, if it is not 60. It is on layer A. The program's name is in
`Header.name`, and each layer has its own in `Common.name`.

`Hesper.values` follows [Hesper's list](parameter-lists.md#hesper).
`Hesper.mods` holds only the routes that differ from the init program:

- `slot` 0–7 is a free route of the matrix, with any source;
- `slot` 8–12 is the route of a dedicated source, in the order of the dedicated
  sources; its `source` is 0.

`source` and `destination` are the numbers of the list, `amount` is −1 to 1.
`Hesper.chord` is the unison chord, in semitones from its lowest note.

### Selkie

Up to four layers, one a timbre. `Selkie.values` follows
[Selkie's list](parameter-lists.md#selkie), the modulation matrix included.
`Common` gives the timbre's keys, channel, `volume`, `pan` and `transpose`.

### Talos

One layer: enabled, keys 0 to 127, volume 1, pan 0. `Talos.voices` has the eight
voices, each with `sound.values` and `mix`, and `Talos.kit` what the kit has
beside them ([Talos's lists](parameter-lists.md#talos)). Read a voice's model
first: what its knobs `shape`, `own_1` and `own_2` do depends on it.

## Patterns

A layer has `pattern_count` patterns, at least one, of which `selected_pattern`
(from 0) is chosen. Only the patterns that differ from an empty one follow it, as
a `Pattern` and its `Row`s. `Pattern.layer` and `Pattern.index` count from 0.

| `Pattern` field | Meaning |
| --- | --- |
| `name` | up to 32 bytes |
| `loop_length` | sixteenth notes, 1–2048 |
| `free_rows` | rows do not start over when the loop does |
| `run` | 0 free, 1 key start, 2 key start and rewind, 3 key step |
| `transpose` | keys transpose it |
| `scale` | 0 none, else 1 + the scale: major, minor, harmonic minor, melodic minor, dorian, phrygian, lydian, mixolydian, locrian, major pentatonic, minor pentatonic, blues, whole tone, half-whole, whole-half |
| `scale_root` | 0 (C) to 11 |
| `record_mode` | 0 a row per note, 1 mono, 2 chord |

| `Row` field | Meaning |
| --- | --- |
| `kind` | 0 note, 1 gate, 2 parameter |
| `note`, `fixed` | a note row's MIDI note, and whether transposing leaves it |
| `target` | a parameter row: 0 off, 1 a parameter, 2 the glide time of a row |
| `target_index` | which [parameter](parameter-lists.md#what-a-parameter-row-moves), or which row from 0 |
| `amount`, `glide` | in 125ths of a percent, −12500 to 12500 |
| `step_count` | 1 to 128 |
| `rate` | 0 whole note, then 1/2, 1/4, 1/8, 1/16, 1/32, 1/64 |
| `feel` | 0 straight, 1 triplet, 2 dotted |
| `direction` | 0 forward, 1 backward, 2 back and forth, 3 random, 4 random walk |
| `swing` | twelfths of a percent above 50 %, 0 to 300 |
| `muted` | |
| `step_format`, `steps` | [the steps](#steps) |

The desktop app and the Mini hold 16 patterns a layer, 32 rows a pattern and 128
steps a row. A device with less room leaves the rest out.

### Steps

`steps` holds only the steps that differ from an untouched one:

```text
L u8 · mask, L bytes · the steps whose bit is set, in order
```

Bit `i % 8` of mask byte `i / 8` is step `first_step + i`. `step_format` is 1
for a note or gate row and 2 for a parameter row. A record holds at most 64
steps: a longer row goes on in a `Row` that has only `first_step`,
`step_format` and `steps`. A row whose steps are all untouched has no `steps`.

A note step is 9 bytes:

| Byte | Meaning | Untouched |
| --- | --- | --- |
| 0 | bit 0 on, bit 1 slide | 0 |
| 1 | velocity, 1–127 | 100 |
| 2 | pitch above the row's note, `i8`, −64 to 64 | 0 |
| 3–4 | length in 256ths of a step, `u16` little-endian, from 16 | 256 |
| 5 | offset in 254ths of a step, `i8`, −127 to 127 | 0 |
| 6 | times it plays, 1–8 | 1 |
| 7 | ramp over the repeats, `i8`, −100 to 100 | 0 |
| 8 | chance, 0–100 % | 100 |

A parameter step is 4 bytes:

| Byte | Meaning | Untouched |
| --- | --- | --- |
| 0 | bit 0 on, bit 1 glide | 0 |
| 1–2 | value in 125ths of a percent, `i16` little-endian | 0 |
| 3 | chance, 0–100 % | 100 |

## Schema

```protobuf
{{#include ../../../../noctum-protocol/proto/noctum.proto}}
```

Text and lists have upper limits, which
[`noctum_protogen`](https://github.com/chris-zen/noctum-synth/blob/main/noctum-tools/src/bin/noctum_protogen.rs)
sets.
