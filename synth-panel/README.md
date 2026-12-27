# synth-panel

A front panel for a 320x240 screen and five encoders, `#![no_std]` and without
hardware. It depends on `synth-core` alone and names no instrument.

It runs the menu, the browser of stored patches, the pages of parameters and the
settings. An instrument has a panel crate of its own, which describes its pages as
data and draws its special views. They are
[`synth-prophet-rev2-panel`](../synth-prophet-rev2-panel), which shows these modules
under its own paths too (`ui::draw`, `encoders` and so on), and
[`synth-chimera-panel`](../synth-chimera-panel).

| Module | Contents |
| --- | --- |
| `draw` | The canvas, colours, waveforms and whole-pixel shapes |
| `widgets` | Columns (knob, list, value), switches, tabs, rules |
| `views` | The status bar, the `Frame` below it, the menu, and the views: patches, parameters, a list of routes, settings |
| `nav` | `Panel`, what a project drives, and `Nav`, the state machine in it; `instrument`, what an instrument implements; `page`, the pages as data; `patches`, the browser; `action`, what the inputs ask for |
| `nav`, smaller parts | `Input`, what an encoder reports; `values`, what turning one does to a parameter; `format`, how values read; `column`, a column built from them; `settings`, the state of the settings pages |
| `settings` | How a project describes its settings as data |
| `encoders` | Pin levels to inputs: quadrature, debouncing, spin, long press |
| `status` | `UiStatus`, lock-free: what the audio, MIDI and storage tasks report |
| `mirror` | `Mirror<T>`, a slot that hands a copy from the audio task to the screen |
| `host` | What a firmware does for the panel |

## An instrument's panel

Implement `nav::InstrumentUi` for a type that holds what the instrument keeps
beside its parameters. It needs:

- `PAGES`: tabs of four knobs and four switches, built with the functions of
  `nav::page`. A knob is a parameter, a choice with names of its own, a waveform, or
  `Special`: code of the instrument, in `column` and `turn_special`.
- `PROGRAMS`: the banks of stored patches, and which are read-only.
- `views`: the menu, with the instrument's `OwnView`s, which `screen` draws.
- `SHORTCUTS`: where shift and a push of each value encoder go.
- `sync`: takes the copy of the playing patch that the audio task made.
- `graph`: the picture under a page's columns.

The other methods have a body, for what not every instrument has: a sequencer,
layers, a special use of shifted turns.

`Panel::new` also takes the first `Values`. They hold the instrument's
`ParamTable`, which has no defaults: load the init patch into them.

An instrument that swaps models turns `models` on. `Key::More` on a page then
replaces its knobs with those that `more` gives for the chosen model, until it is
pushed again, another page opens or a model without settings comes. Such a model
gets no key.

`Key::Pick` opens the list of a choice over the page, where each turn is chosen at
once, and shift with the first value encoder steps that choice. `Key::Custom` is
a switch that the instrument carries out itself, in `push_custom`. The feature
also adds `Widget::Modulated`, a knob with an outer arc that shows how far routes
take it, and `Widget::FittedValue`, a big value written in smaller letters when
it is too wide for its column.

The instrument of [`nav/tests.rs`](src/nav/tests.rs), with two pages and one view, is
the smallest example. The Rev2's is in
[`ui/nav/mod.rs`](../synth-prophet-rev2-panel/src/ui/nav/mod.rs).

## Features

| Feature | Adds |
| --- | --- |
| `standalone` (default) | A lane width and a filter for `synth-core`, to build this crate alone. A panel crate turns the default off: its instrument picks them |
| `settings` | The settings pages |
| `models` | `Key::Pick`, `Key::More` and `Key::Custom`, `Widget::Modulated` and `Widget::FittedValue` |
| `testing` | A screen in memory, for tests. Needs `std` |

## Where the code goes on the Daisy

The linker script of the [Daisy firmware](../hardware/daisy/firmware) places code
by the path of the module that defines it. `draw`, `widgets`, `nav` and `views` go
to D2 SRAM. `status`, `mirror` and `encoders` do not: tasks with a deadline call
them. A module added here needs its rule there, or the build's layout check fails.
The same holds for the panel crate of an instrument.

Room there is short. The compiler inlines most of the panel into the task that
draws, and code called from several places then exists several times. Some functions
are `inline(never)` for that reason: build the firmware and compare sizes before
adding or removing one.

## Tests

```bash
cargo test -p synth-panel --all-features
```

The pictures and the behaviour of the Rev2 panel are pinned by hashes in
[`synth-prophet-rev2-panel/tests/golden`](../synth-prophet-rev2-panel/tests/golden),
which cover most of this crate:

```bash
cargo test -p synth-prophet-rev2-panel
cargo test -p synth-prophet-rev2-panel --features settings
```

A mismatch writes the picture under `target/tmp/golden/`. After a change that is
meant to be seen, look at those pictures, then record again with
`UPDATE_GOLDEN=1`, with and without `settings`.
