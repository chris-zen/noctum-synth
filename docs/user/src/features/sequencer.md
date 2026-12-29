# Sequencers

Each layer has up to 16 [patterns](#patterns) and plays one of them. A Prophet
Rev2 has two sequencers instead, a polyphonic and a gated one. Their
[sequences](#rev2-sequences) become patterns when a program is loaded, and
patterns that a Rev2 can play become sequences when a program is sent to one.

[Talos](../instruments/talos/desktop.md#sequencer) has no layers, scales or gate rows: each
of its note rows plays a drum, and keys neither start nor transpose a pattern.

## Patterns

A pattern is a set of rows that loop together (`noctum_core::sequencer`): note
rows, [parameter rows](#parameter-rows) and at most one [gate row](#gate-row).

- **A row** has a number of steps, a rate (1/1 to 1/64, each straight, triplet or
  dotted), a direction (forward, backward, back and forth, random, random walk), a
  swing from 50 to 75 % and a mute. Back and forth plays the first and the last
  step once per turn. A muted row does nothing but its position keeps moving.
  Steps past the number of steps are kept.
- **A note row** has a note and plays one at a time. With **Fixed notes** played
  keys and the scale do not change its notes, as for drums.
- **A note step** is on or off and has a velocity, a pitch of up to 64 semitones
  around the row's note and a length from 1/16 of a step to the whole row. The
  row's next note cuts a longer one. A step that is off does not. With swing, a
  length of one step still ends where the next step starts. It also has:
  - **Offset**: up to half the way to the step before or after. It moves the whole
    note, its end included, and steps never change order. An early first step
    plays before the loop ends, except when the pattern starts.
  - **Repeat**: the note plays 1 to 8 times, spread evenly over the step. **Ramp**
    fades the velocity in or out over them. A length up to one step is a share
    of each part; a longer one holds the last note. The row's next note ends the
    repeats that are left.
  - **Chance**: how often the step plays, picked once for all its repeats. A
    skipped step is like one that is off: a note that sounds goes on.
  - **Slide**: the note before moves to this step's pitch without a new attack,
    if it lasts until here. If it does not, the step starts a note as usual. With
    the layer's glide on, the pitch glides there, otherwise it jumps. The same
    pitch makes a tie. Only the first repeat slides.
- **The loop** has a length in sixteenth notes, whatever the rates of the rows.
  When it ends every row goes back to its start, unless **Restart** is off.
  A note that sounds keeps its length across the end of the loop.
- **Transport.** Play starts the pattern from its first step. Stop ends its notes
  and keeps the position, and MIDI Continue goes on from there. The layer's BPM
  sets the tempo. Clock Divide does not apply, as each row has its own rate: it
  is for the arpeggiator. Notes fall on exact frames, and rows of
  different rates never drift apart. With an external MIDI clock the pattern
  starts at the first clock after Start, and waits when the clocks stop. In Slave
  No S/S mode MIDI Start and Stop do nothing. A new program starts its pattern at
  the next sixteenth note counted from Start, and so does a pattern that follows
  one that keys run.
- **Layers.** In Normal mode Play and Stop are for the edited layer. In Stack and
  Split they are for both.
- **Keys** play beside a running pattern, unless they [transpose
  it](#keys-and-scale). The arpeggiator is suspended while a pattern runs with
  the transport.

### Several patterns

One pattern of a layer is selected. It plays, it is the one the editor shows, and
the patch remembers which it is.

- **Selecting another** while one plays waits for the end of its loop. In key step
  it waits for the next key. It can also start at once, and does when nothing
  plays. Selecting a third one replaces the one that waits.
- **When it starts**, it starts from its first step. Notes of the old pattern end,
  and its parameter rows let go of their parameters. An early first step of the
  old pattern is left out when another one follows.
- **An empty pattern** is silence, as long as another one has rows.
- **Removing** the pattern that plays starts the selected one at once.

### Keys and scale

**What starts it**, for each pattern:

| Starts with | What happens |
|---|---|
| Sequence | Play and Stop, or MIDI Start and Stop |
| Key | It starts with the first key and stops with the last, whatever the transport does and without waiting for a MIDI clock. A new key starts it again, or goes on with the next step if **Retrigger** is off. When it stops, the parameter rows hold their values. The sustain pedal does not keep it going |
| Step | Every key plays the next step of all rows; a chord plays one per key. Rates, offsets and the loop do not count, so each row goes round after its own number of steps. Keys that are still held go on with a gate row. Only the start of the transport goes back to the first step. Note lengths, repeats and glides still follow the tempo |

**The scale** has a root and one of 15 types, from major to blues. Each note plays
as the nearest one of the scale, the lower of two, while the steps keep the notes
they had. **None** leaves all twelve.

**Transpose** makes the keys move the notes of the pattern. Off, they sound
beside it. Middle C (MIDI 60) is no change, and a key above or below moves the notes
by as many semitones. With a scale, it moves them by as many notes of the
scale instead, so that a melody keeps its shape.

Keys that transpose do not sound. The last one pressed counts, from the next note
on, and stays after it is released, also in another pattern. A new program starts
without a change.

**With the arpeggiator on**, it depends on what starts the pattern:

- Sequence: the pattern plays and the arpeggiator waits.
- Key: the arpeggiator plays and the pattern waits, so the editor does not offer
  **Key** while the arpeggiator is on. On Selkie, a pattern with only parameter rows
  runs while the arpeggiator plays, and can use it.
- Step: both play. Each arpeggiator note plays the next step, and a
  gate row plays that note.

### Gate row

A gate row plays the keys that are held, like a gate in a modular system. While the
pattern runs with one that is not muted, keys sound only through it.

- A step that is on plays all held keys together, with fresh envelopes. A step that
  is off is silent.
- Its steps are those of a note row. The velocity scales that of the keys, and the
  pitch moves all of them.
- A key pressed while the gate is open sounds at once. While it is closed, the key
  waits for the next step that is on.
- With one step per key, the gate stays open until the next key, or until no key is
  held.
- The sustain pedal keeps keys held, but no step gets longer.

### Parameter rows

A parameter row moves one parameter of the layer, for all its voices. It adds to
what the knob is set to.

- **Destination**: any destination of the modulation matrix, or the glide time of
  another parameter row. Parameters that are choices, such as the filter type, are
  no destinations.
- **Amount**, from -100 to 100 %, scales the steps. A full step then moves the
  parameter as far as a matrix route of the same amount. The pitch of an
  oscillator is the exception: it moves by 62.5 semitones, so that a 125th of the
  range is half a semitone, as on a Rev2.
- **A step** is on or off and has a value from -100 to 100 % and a chance. A step
  that is off, or skipped by chance, holds the value before it, also across the
  end of the loop.
- **Glide**: a step jumps to its value, or glides there over the row's **glide
  time**. The glide starts fast and slows down: after the glide time it is 63 % of
  the way. The time follows the curve of the Rev2's Slew. The value moves every eight frames.
- **Without effect** the row leaves its parameter alone. That is so when it is
  muted, when the pattern is stopped, and after a start until its first step that
  is on. A row that is no longer muted, or a pattern that continues, picks up the
  value where it is.
- **As a matrix source.** While the pattern has rows, **Seq 1** to **Seq 4** in the
  modulation matrix are its first four parameter rows from the top. They give the
  value with its glide, without the row's amount. A row without a destination is
  only a source.

A row that sets a glide time adds its value, times its amount, to the glide time of
the other row. It follows that row when rows are added, removed or moved, and
has no destination any more when that row is removed.

### Recording notes

While a layer records, its keys sound and are written into the selected pattern.
They neither start nor transpose it: the pattern plays with the transport, whatever
starts it otherwise. A pattern without rows runs too and gets its rows from the keys.

- **Stopped**: the keys held together are one chord. It fills the step at the cursor
  once all are released, and the cursor moves on.
- **Playing**: a note goes to the nearest step of its row, with the time between them
  as its offset, and its length and velocity. It is written when the key is released,
  and plays from the next pass on. With **Quantize** on they go exactly on
  the steps.
- **Replace**: notes are added unless this is on. Stopped, a new note then takes the
  place of what the step had. While the pattern plays, the first new note clears the
  old ones, and the following passes add.

A setting of the pattern chooses the row:

| Record as | Row of a note |
| --- | --- |
| **Per pitch** | The row with its pitch, or a new one. That copies the settings of the row that took the last note, or in an empty pattern has sixteenth notes for the whole loop. In a full pattern the note goes to a row that is free at that step, as a pitch offset. |
| **Mono** | The selected row, as a pitch offset. The last key counts, and a key pressed before the last one is released slides. The first note into an empty row becomes the note of the row. |
| **Chords** | The first row that is free at that step, as a pitch offset. The notes of a chord go from the lowest up. A new row is made when none is free. |

A note that finds no row is not recorded, and the editor says so.

The engine writes nothing itself. With `RecordPattern` it reports each key and where it
falls in every row, and `noctum_core::sequencer::PatternRecorder` in the host turns that
into the same `BankEdit`s as editing by hand, so a recording can be undone. Another
program, or a change of the layers, ends the recording.

### Editing and storage

Editing never stops the pattern. A change is sent to the engine as a small
`BankEdit`; loading a program starts its pattern again, and so does a change of
what starts it. A change to the step whose value a parameter row holds is heard at
once.

A pattern has up to 32 rows of 128 steps with the `large-patterns` feature
(desktop, Raspberry Pi and Orange Pi), which takes 41 KB. Without it, as in the
Daisy builds, it has up to 8 rows of 64 steps in 5 KB: room for a full Rev2
sequence of six notes by 64 steps. A layer then has up to 2 patterns instead of
16. A patch file with more patterns, rows or steps than fit is an error, and so
is a pattern with fields that this version does not know: loaded without them, the
next save would lose them. A file with patterns has schema version 3, which builds
from before patterns refuse; other programs keep version 2.

Patterns are not part of a `Patch`. The host keeps them in memory of its own and
hands them to the engine with the program: see
[Programs with patterns](../../developers/instruments/hesper/host-control-and-rendering.html#programs-with-patterns).

Patch files (JSON) store them under `patterns` in each layer: which one is
`selected`, and their `list`, with only the steps and settings that were changed.
Patches without any have no such field. The `sequence` from before
patterns is still read.

The Daisy keeps programs as a Rev2 does, with sequences, and makes patterns of them
when it loads one. It plays patterns but does not edit them. The Mini stores
patch files, as the desktop app does.

## Rev2 sequences

`noctum_hesper::instrument::sequencer::convert` turns the two sequences of a layer into
patterns and back. Programs from a Rev2 (SysEx), the factory banks, the Daisy's
storage and old patch files all go through it.

### From a Rev2

Each sequence with steps gets a pattern, the gated one first, and the one that the
program plays is selected. The desktop app names every pattern without note rows
**Gated** and the others **Polyphonic**, so its pattern buttons choose between the two
sequences.

| Polyphonic sequence | Pattern |
|---|---|
| Six lanes | One note row for each lane with notes |
| A note | Half a step long |
| Ties after it | As many whole steps more |
| End of the sequence | The number of steps of every row |
| Play and Stop only | Plays with the transport; keys sound beside it |

| Gated sequence | Pattern |
|---|---|
| Tracks 1 to 4 | Four parameter rows, which are also **Seq 1** to **Seq 4** |
| Track 1 opens the envelopes | A gate row, with steps half a step long |
| Rest | A step that is off: the parameter holds its value |
| Reset | The number of steps of the row |
| Slew on track 2 or 4 | A row that sets the glide time of the row above |
| Normal | Key, with Retrigger |
| No Reset | Key, without Retrigger |
| No Gate, No Gate / No Reset | The same two, without a gate row |
| Key Step | Step |

Clock Divide becomes the rate and the swing of every row. A step of a gated track
to an oscillator's pitch is still exactly half a semitone.

### To a Rev2

A Rev2 gets the selected pattern and, for its other sequencer, the first pattern
of that kind. Only patterns that play exactly the same there are sent. For
another one the sequence stays empty when a program is sent, and the app says why
next to the transport.

It fits if it has either up to six note rows that play with the transport, or up
to four parameter rows and a gate row that play with keys. Then:

- Every row has the rate and swing of the layer's Clock Divide, plays forward and
  has no more steps than the sequence: 64, or 16 for a gated one.
- Notes are half a step long, or two or more whole steps. **A note of one step,
  which is what the editor draws, does not fit.**
- No step uses offset, repeat, chance or slide, and keys do not transpose.
- Values of parameter rows are one of the Rev2's 125 steps, at an amount of 100 %.

`Misfit` in the code lists every reason.

While the app is connected to a Rev2, an edit is sent at once as long as the pattern
fits. A pattern that no longer fits is left as it was on the Rev2. A change made on
the Rev2 goes into the pattern of that sequence, or a new one, and never replaces a
pattern that does not fit.
Muted rows stay: a Rev2 does not get them. A muted parameter row is replaced only when
the Rev2 has values other than 0 for its track.

Changing Clock Divide in the app changes only the arpeggiator. On a Rev2 it changes
the sequence too, so the pattern then no longer fits.

### Differences from a Rev2 program played before patterns

All 512 factory programs play the same notes, values and gates as with the gated and
polyphonic sequencers that patterns replaced, except for these:

- With swing the long step now comes first, as in every pattern.
- Steps fall on the exact time, and no longer drift by rounding.
- A key pressed in a gated sequence starts its note once. Before, it started on one
  voice and again on another, so free-running LFOs and noise differ, and key-synced
  LFOs and glide now work there.
- With unison, lifting the top key waits for the next step before the key under it
  sounds.
- Key Step plays all held keys at each step, not only the newest.
- No Reset counts its steps from Play, not from the first key.

## Desktop editor

Open the **Sequencer** tab. Layer A/B selection follows the main edit layer. The
Sound and Sequencer tabs show the same **Layers** and **Sequencer** bars above
their scrolling content. The Sequencer bar has the BPM, **Arp Div** (the Clock
Divide, which now sets only the steps of the arpeggiator), Play/Stop and Record.
On the Sound tab it also has **Pattern**, which chooses the layer's pattern:
segmented buttons for 2 to 6 patterns with short names, else a list. As with the
patterns of the Sequencer tab, the change waits for the end of the loop, and
choosing the waiting one (**…**) again plays it now.

### Editing a pattern

The tab shows the layer's selected pattern. The **+** below the
rows adds one at the end, and asks for its kind: **Note**, **Parameter** or
**Gate**. The steps of a new parameter row are on, with a value of 0, which leaves
the parameter alone.

Dragging the header of a row moves it to another place; Escape cancels. The row
plays on. **Seq 1** to **Seq 4** follow the new order of the parameter rows.

**Record** (or R) in the Sequencer bar records the keys into the pattern, see
[Recording notes](#recording-notes). The **Recording** line has how: the kind of row,
**Replace** and **Quantize**.

The **Pattern** section has these parts:

- **The icons** name the selected pattern, copy it, paste the copied one after it (also in the
  other layer or another patch), duplicate it, and remove it after a question.
- **The patterns**, a button for each, called **Gated**, **Polyphonic** or **Empty**
  after its rows if it has no name. The Micro does not keep names. A click selects one, and dragging moves it to another place. An
  arrowhead marks the one that plays, and dots the one that waits; a click on that one
  starts it at once. **+** adds an empty one at the end.
- **Playback**: the settings of the selected pattern. What starts it, whether keys
  transpose it, the length of its loop, whether the rows restart with it, and its scale.
- **The time bar** above the rows: the triangles mark the start and the end of the
  loop. Drag the end to change the length.
- **Recording**: how the next notes are recorded.
- Next to the **+** below the rows, how they are shown: what the steps say, **Zoom**, **Fit** and
  **Follow**. It changes nothing in the pattern.

With a scale, a new note row
gets its next note, the names of rows outside it are orange, and Shift with Up or
Down moves a pitch by notes of the scale.

Each row shows only its own steps; a step fills its cell in a dark shade, and the bright part's height is the
velocity. A longer note also fills the steps it reaches into. An arrowhead marks
a step that slides. The grid does not draw an offset. Lines mark the bars and, shorter, the beats. A click turns a
step on; on a step that is on it moves the cursor there, and a second click
turns the step off. The panels below the grid edit the row and the step at the
cursor.

Parameter rows are taller. A bar goes up or down from the middle to the value of a
step, a step that glides has a slanted line, and a thin line shows the value that
the steps after it hold. Pitches are shown and changed in half semitones, anything
else in percent.

**Shift and drag** over the steps of a row draws what is shown: velocity, pitch,
length and so on, or the value of a parameter row. It changes only notes that are on, and turns on
the steps of a parameter row. A stroke is one step of undo.

**Zoom** sets the width of a sixteenth note and **Fit** fits the pattern to
the window. With **Follow** the grid scrolls with playback, except for three
seconds after the cursor moved.

These keys work in the Sequencer tab. The keys that play notes keep working beside
them.

| Key | Action |
|---|---|
| Arrows | Move the cursor |
| Enter | Turn the step on or off |
| Backspace | Clear the step |
| 1 to 6 | Show velocity, pitch, length, offset, repeat, chance. On a parameter row: 1 value, 2 chance |
| 7 | Turn slide on or off, or glide on a parameter row |
| Shift + Up, Down | Raise, lower what is shown. On a parameter row it turns the step on |
| Shift + Left, Right | Shorten, lengthen the note by a quarter of a step |
| M | Mute the row |
| Page up, Page down | Select the pattern before, after |
| Space | Play, stop. Also in the other tabs for a layer whose pattern has rows |
| Cmd + C, V | Copy the step, paste it into a row of the same kind |
| Cmd + Z | Undo. Undo and redo do not interrupt them, unless they change the layer mode, the split point of a split, or very many steps at once |

The Analysis window has its own Space.

## Current exclusions

Starting the sequencer from a pedal or audio input, and sending the notes it plays to
a MIDI output, are not implemented. What a Rev2 records is not followed while it
records: send the program from the Rev2 afterwards.
