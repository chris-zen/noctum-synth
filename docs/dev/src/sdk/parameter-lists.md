# Parameter Lists

What each position of a sound's values means in the
[preset format](preset-format.md) and in an `Edit` of the
[MIDI link](midi-protocol.md). These are the files that the tests compare the
code with, so they are what the code does. A position and a choice never change
their meaning; lists only grow at their ends.

## Hesper

Position, key, kind, range and default; then the sources, destinations and
dedicated sources of the modulation matrix by number.

```text
{{#include ../../../../noctum-hesper/tests/golden/params-v1.txt}}
```

## Selkie

Position, key, name, kind, range and default. The last column is for the old
patch format; ignore it.

```text
{{#include ../../../../noctum-selkie/tests/golden/params-v1.txt}}
```

## Talos

Three lists, `sound`, `mix` and `kit`, each with its position, key, range and
choices. Voice 1 stands for all eight.

```text
{{#include ../../../../noctum-talos/tests/golden/params-v1.txt}}
```

## What a parameter row moves

The `target_index` of a [pattern's parameter row](preset-format.md#patterns):

| Instrument | `target_index` |
| --- | --- |
| Hesper | a destination of the modulation matrix, by its number above |
| Selkie | the position of one of: the exciter's colour, shape, contour and level, the resonator's structure, brightness, damping and level, glide, damper, the two LFO rates, the eight matrix amounts, delay mix and reverb mix |
| Talos | for a voice, `voice × 16 + p`; for the kit, `128 + k` |

For Talos, voices count from 0 and `p` is: 1 tune, 2 decay, 3 color, 4 shape,
5 own 1, 6 own 2, 7 level, 8 pan, 9 drive, 13 delay send, 14 reverb send. `k` is:
1 drive, 2 level, 3 delay time, 5 delay feedback, 6 delay tone, 7 reverb decay,
8 reverb tone. These numbers are not the positions in the lists above.
