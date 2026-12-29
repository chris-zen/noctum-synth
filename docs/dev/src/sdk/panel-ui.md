# Front Panel UI

The front panel is a 320x240 screen and five encoders, on the Micro and the Mini.
[`noctum-panel`](https://github.com/chris-zen/noctum-synth/blob/main/noctum-panel/README.md) has what every instrument shares:
the menu, patch browser, parameter and settings pages, drawing, status bar and
encoder decoding. It touches no hardware and names no instrument.

| Crate | Adds |
| --- | --- |
| [`noctum-hesper-panel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-hesper-panel) | Hesper's pages, special knobs and views of layers, matrix and sequencer |
| [`noctum-selkie-panel`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-selkie-panel) | Selkie's pages, model drawings and mod matrix |

A firmware runs a panel as a screen task of its own. The audio task reports to it
through `UiStatus` and hands over a copy of the playing patch through `Mirror<T>`,
so that drawing never holds up audio.

To write one for a new instrument, see
[An instrument's panel](https://github.com/chris-zen/noctum-synth/blob/main/noctum-panel/README.md#an-instruments-panel).

## Tests

Every screen is drawn on a computer and compared by hash, so a change that moves a
pixel shows. See [Tests](https://github.com/chris-zen/noctum-synth/blob/main/noctum-panel/README.md#tests).

## On the Daisy

The linker script places the panel's code in slower memory by module path, so a new
module needs a rule there. The build's layout check fails without one. See
[Memory layout](../platforms/daisy.md#memory-layout).
