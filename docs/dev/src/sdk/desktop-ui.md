# Desktop UI style guide

How the desktop app and the instruments in it look and behave. Read it before
adding or changing a panel. The shared parts are in `noctum-desktop-core` (see
[Workspace Map](workspace.md)):
[`widgets`, `layout`, `icons` and `theme`](adding-an-instrument.md#hosts). Sizes
and colours are those of the Rev2. What is marked *planned* is not built yet, and
[Known gaps](#known-gaps) lists where the app does not follow the guide.

The rule behind the others: someone who knows one instrument can use the next.
The same thing looks the same, is in the same place and answers the same way. An
instrument is free in *which* modules it has, not in how a module works.

## The window

One window for every instrument. The shell, `noctum-desktop`, draws the top bar,
the status bar and the Analysis window; the instrument draws the page of each
tab. The name at the top left is the selector of the instrument.

```text
┌───────────────────────────────────────────────────────────────────────────────────┐
│ [Prophet Rev2 ▾]  Sound  Sequencer  Settings │ Analysis  Stop All  Keys C3 Vel 0.8 │
│                                                       Master ◔ -3 dB  Off Synth Ext Both │
├───────────────────────────────────────────────────────────────────────────────────┤
│ Patches bar                                                                       │
│ Layers bar                      (only with layers)                                │
│ Sequencer bar                   (only with a sequencer)                           │
│ ┌ Module ───────────────┐ ┌ Module ───────────────┐                               │
│ │                       │ │                       │        (scrolls)              │
│ └───────────────────────┘ └───────────────────────┘                               │
├───────────────────────────────────────────────────────────────────────────────────┤
│ Voices 3/16 │ callback and render times                                           │
└───────────────────────────────────────────────────────────────────────────────────┘
```

| Part | Belongs to | Rule |
| --- | --- | --- |
| Top bar | Shell | The same on every tab and instrument. One row when it fits, else two. An instrument adds nothing to it |
| Bars | Core, filled by the instrument | Always in this order. They do not scroll |
| Pattern editor | Core (`sequencer`), over the instrument's patterns | The Sequencer tab below its bars |
| Modules | Instrument | The only part it designs |
| Status bar | Shell | Voices, timing, and why an instrument could not be selected. *Planned:* other audio errors |

- **Supported width: 900 points and up.** At 900 nothing is cut off and nothing
  scrolls sideways except a module's own grid.
- Pages scroll vertically. Nothing opens by growing the window.
- Only Analysis has a window of its own.
- A part the instrument lacks is left out, not greyed: without a sequencer
  (`InstrumentInfo::sequencer`) there is no Sequencer tab. If that was the saved
  tab, Sound opens, and the choice stays saved until another tab is opened.

## Modules

A module is one part of the instrument that a player would name: Oscillators,
Low-Pass Filter, Exciter.

- **Order follows the sound**, left to right and top to bottom: sources, shaping,
  amplifier, modulators, modulation matrix, arpeggiator, effects, the rest.
- **Frame:** `layout::module_panel`. Title in bold at the left; at the right only the
  choice that changes the whole module, such as its engine or model; a line; the
  controls.
- **Always open.** No folded sections: a hidden setting that sounds is a trap. A
  module too large to show whole gets a selector for its parts, as the LFOs and the
  compact view of the modulation matrix have: it shows which parts are in use.
- Two modules that belong together are a `layout::module_pair`. The arpeggiator, the
  effects and what is left of the instrument close the page on one
  `layout::closing_row`.
- Modules in a row have equal heights (`layout::equal_height_columns`,
  `layout::equal_height_row`). Two columns from 860 points, below that one.
- When a choice changes which controls apply, they take the place of the old ones
  and the module keeps its size. The rest of the page does not move. Give the row that
  changes the height of the tallest it can hold, also when it is empty.

| Measure | Points |
| --- | --- |
| Between modules, and between bars | 8 |
| Inside a module's frame | 10 at the sides, 8 above and below |
| Control cell | 46 x 64; wider for a name that does not fit (`layout::control_cell_sized`) |
| Between cells | 12 |
| Between segments of one control | 1 |

## Controls

Choose by what the value is, not by what fits:

| Value | Control |
| --- | --- |
| Continuous | Knob |
| On or off | Framed toggle that carries its name (`Clk Sync`), lit when on. A checkbox only in Settings |
| 2 to 6 choices with short names | Segmented buttons |
| More, or long names | Drop-down |
| Which part is being edited (LFO 1 to 4) | Numbered buttons. A part that is in use but not selected has the *active* fill |
| An action | Plain button with a verb: Save, Init |

Buttons in a row of knobs stand level with the dials, with their name under them where a
knob has its label. A row of knobs is aligned at the top (`horizontal_top`), else a
taller cell shifts its neighbours.

In a dense row or grid (a modulation slot, the tempo, the step panel) a number to
drag takes the place of the knob. Sliders are for the step panel, the split point
and Analysis, not for modules.

### Knobs

- 32 points, label under it, value under the label, both at 11 points. Master is
  22, with its value beside it.
- Drag to turn, double-click for the default, click the value to type.
- The value is in a unit people use, and typing accepts what is shown: `1.2 kHz`,
  `350 ms`, `-3 dB`, `C3`. `0.00` to `1.00` only where there is no unit.
- Knobs around zero show a sign.
- Range and hover text come from the `ParamSpec`. The default comes from the
  instrument's init patch. Do not write either again in the panel.
- Where the instrument has a CC map, right-click opens a menu
  (`midi_learn::knob_menu`): Reset, MIDI Learn, and Forget with the present CC. It says
  which controllers cannot be learnt. While a knob waits it is framed and its label
  reads `Turn…`; one that leaves the page stops waiting. No CC numbers on the panel.

### Labels

- At most 10 characters under a knob, in title case: `Env Amt`, `Pan Sprd`. The full
  name is in the hover text.
- Leave out what the module's title says: `Level`, not `Exciter Level`.
- The same thing has the same name in every instrument. These are taken: Attack,
  Decay, Sustain, Release, Amount, Freq, Mix, Clk Sync, Velocity, Bend Range,
  Glide.
- British or American: *Colour* against the code's *color*. The panel follows the
  instrument's `ParamSpec` labels.

### Hover text

One sentence on what it does to the sound. A disabled control says why and what to
do: "Select a MIDI output device in Settings".

## Colour and type

Colours come by role from `noctum_desktop_core::theme`, never as numbers in a
panel. An instrument has **no accent colour of its own**: the selector says where
you are.

| Role | From | Value (dark) |
| --- | --- | --- |
| Selection, knob arc | egui `Visuals` | egui's selection colour |
| *Active*: in use, not selected | `theme::active` | `#00375A` |
| Running | `theme::running` | `#50B464` |
| Unavailable | `theme::unavailable` | `#DC5050` |
| Apply, with changes waiting | `theme::apply` | `#2864B4` |
| Warning, error | egui `Visuals` | egui's warning and error colours |
| Plot background, grid, labels | `theme::plot_background`, `plot_grid`, `plot_label` | `#141418`, `#32323A`, `#787882` |
| Input traces, left and right | `theme::input_left`, `input_right` | `#FF962D`, `#FFCD50` |
| Output traces, left and right | `theme::output_left`, `output_right` | `#50CDFF`, `#507DFF` |
| Notes | `theme::note`, `note_shade` | `#5FB0E6`, shade `#2C5673`; light: shade `#C2DEF2` |
| The note or value that plays | `theme::note_playing` | `#F4F4F4`; light: `#F29E2E` |
| Parameter rows | `theme::param`, `param_shade` | `#BBA2EE`, shade `#4A3D6B`; light: `#8B6FD6`, shade `#DED5F6` |
| Recording | `theme::recording` | `#A02020` |

The pattern grid has roles of its own for its steps, row names, text, lines and
cursor, in the same module.

- Colour never says something alone: add a word, a shape or a position.
- Both themes must be readable. The roles of the pattern editor have a light
  value. *Planned:* one for the others; today those are the same in both.
- egui's own fonts and sizes. Bold for titles only. Fixed-width digits where a
  number changes while you look at it.
- Icons only where the action is well known (copy, paste, remove) and always with
  hover text. Draw them with `noctum_desktop_core::icons`: the font lacks many.

## Behaviour

- **Heard at once.** A change to the sound applies while dragging. Only what
  restarts the audio waits for **Apply**, and says so.
- **Nothing lost.** Every change goes into the history, whoever made it. A load
  or Init needs no question, because undo brings the sound back. Deleting files
  asks, and goes to the trash.
- **Moved elsewhere, seen here.** A value changed by MIDI or the AI moves on the
  panel in the same frame it arrives.
- **Switching instruments** keeps each one's patch, unsaved edits, history, scroll
  position and place in the browser. It asks nothing.
- **No surprises in level.** Nothing the user does to a panel raises the master
  volume.
- **Errors** stand where the action was, in words, until the next try. The
  console is not a place for them.

### Keys

These belong to the shell, and no instrument may use them otherwise:

| Key | Does |
| --- | --- |
| Cmd/Ctrl+Z, with Shift | Undo, redo |
| Cmd/Ctrl+O | Patch browser |
| Cmd/Ctrl+F | Search, in the browser |
| Space | Play or stop, with a sequencer |
| A to `;`, W to P, Z X C V | Notes, octave, velocity, with Keys on |

No key acts while a text field has the focus. Arrows, Enter and Esc go to the
browser while it is open, then to the pattern editor on its tab.

## Settings

- Two parts, in this order: the app (MIDI, Audio, MCP, General), then a section
  headed with the instrument's name.
- **Apply changes** in the Audio panel applies everything that needs a new audio
  session. While a setting of the instrument waits, the button is also beside the
  instrument's name.
- A choice belongs in Settings if it is about this computer or the quality of the
  render. If a patch should remember it, it belongs in Sound.
- **Words.** *Setting*: the app's. *Parameter*: the instrument's, saved in a
  patch or global to the instrument. Never "global settings".

## For a new instrument

Ticked for Selkie, the second instrument. Copy the list unticked for the next.

- [x] Every parameter in its table can be reached on the panel, or is `hidden`. Test
      it over the table: find each control and move it (Selkie's `ui/panel.rs`)
- [x] Modules follow the sound's path, none is folded
- [x] Only core's widgets and theme roles; no colour or knob size of its own
- [x] Nothing cut off at 900 points, in both themes
- [x] Labels of 10 characters or fewer, shared names used as listed
- [x] Values in units, and typing reads back what is shown
- [x] Each control moves when MIDI or an MCP tool changes it
- [x] Undo, redo, Save, Save As, Init and the browser work
- [x] No note hangs when switching away with keys held

### What the second instrument taught

- A module that draws what the Rev2 draws takes core's part for it, and only fills it:
  `widgets::{arpeggiator, shape, choice, modulation}`, `layout::{module_pair, closing_row}`,
  and `sequencer::{control_bar, tempo_drag, division_combo}` for tempo without a sequencer.
  Move a part to core when the second instrument needs it, not before.
- A `ParamSpec` label says which part it is of (`Env Attack`, `Saw Width`). The panel
  leaves that out; a test keeps the names to 10 characters.
- A spec of 0 to 1 says nothing of a time or a pitch. Show what the engine makes of it,
  with the engine's own law, and search the law backwards for what is typed.
- A page test that finds controls by parameter, not by text, outlasts a new layout. One
  that asks that no text is cut off, wraps or lies on another finds crowding that a layout
  record only shows.

## Known gaps

Where the app differs from the guide today. Do not copy these.

| What | Where |
| --- | --- |
| Colours written as numbers | Oscillator and filter design views, some marks in the analysis views |
| The text of Record, while it records, is hard to read in the light theme | Sequencer bar |
| Defaults and ranges written again at each knob | The Rev2's parameter panels |
| Knobs have no hover text | The Rev2's parameter panels |
| Checkboxes for on and off outside Settings | Sequencer and Analysis |
| An audio device that fails to start is reported only on the console | Status bar |
| A failed write of the autosave or of the history is not reported | Patches bar |
| The step panel is cut off near 900 points | Sequencer |
