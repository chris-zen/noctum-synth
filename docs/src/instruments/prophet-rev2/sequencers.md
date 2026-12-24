# Sequencers

Each layer owns two Prophet Rev2-compatible sequencers. The **Sequencer Type**
switch selects which one is active; sequence contents for both types remain in
the patch when the switch changes.

## Polyphonic sequencer

The polyphonic sequencer has up to 64 steps and six note/velocity lanes per
step. Its **Length** (1–64) sets where playback loops. Live notes play over a running sequence without changing its pitch. To
transpose the sequence, enable **Record** while it is playing and press a key;
middle C is the reference pitch. Starting playback again restores the recorded
pitch. Live-play notes remain separately owned, so stopping or clearing the
sequence cannot release a live note at the same pitch.

- Ordinary notes gate for half a step.
- A tie holds the preceding lane note through the entire tie step; the following
  note, rest, reset, or tie determines what happens next. A leading tie is silent.
  A tie on lane 1 also holds every unused lane, which is how a chord is tied.
- A rest silences its lane.
- A step with all six lanes empty is silent. It does not end the sequence; the
  Length does.
- With unison on, sequencer notes play through the unison stack as keys do, so
  detune and chord memory apply. When a step holds several notes, the patch's
  key priority picks one. This is inferred from the factory programs, such as
  chord-memory patches whose sequences store single notes.
- In Normal mode, UI Play and Stop address the edited layer. In Stack and Split
  modes they address both audible layers so dual-layer factory sequences play as
  a complete preset. MIDI transport remains layer-addressed. Stop releases only
  sequencer-owned voices and retains the playback position; Continue resumes
  from that position, while Start restarts at step 1.
- The arpeggiator is suspended while poly playback is active and resumes without
  orphaning notes when playback stops.
- MIDI Start/Stop controls poly playback in Slave mode. Slave No S/S ignores
  transport while still following Timing Clock.

### Step recording

Press **Record**, then play a chord. A chord is committed when the last physical
key is released. Sustain does not delay this commit. Up to six unique notes are
stored with their original velocities; further held notes are ignored and the
editor shows an overflow warning. Lanes a chord does not use stay empty, and
Rest and Tie are written to lane 1 only. Repeated Note On for an already-held pitch
does not create a duplicate lane.

Stopping recording or replacing the program cancels a partially held chord.
Each committed chord advances the cursor, which wraps to step 1 after the last
step of the Length. Recording never changes the Length.

### Length

Shortening a sequence keeps the steps past the end: they are saved in patch
files and return when the Length is raised.

A Rev2 has no length setting: its sequence ends at the first step whose six
lanes are all empty. The app translates both ways:

- A Rev2 program, or a patch file saved without a length, ends at its first
  empty step. A sequence with nothing in it gets 16 steps.
- A program or live edit sent to a Rev2 carries an empty step right after the
  last one (when the Length is below 64), and sends an empty step inside the
  Length as a rest so the sequence does not end early. What the app holds in
  that end step is therefore not in the hardware copy. A sequence with nothing
  to play is sent as it is.

Editing a single step on the Rev2 itself does not change the Length in the app.

## Gated sequencer

The gated sequencer has four independent 16-step modulation tracks. Values
0–125 are normalized modulation values, 126 resets that track to step 1, and 127
is a rest. The **Length** (1–16) loops all four tracks, and a reset can still
loop one track earlier. As with the polyphonic Length, steps past it are kept
and saved in patch files. A Rev2 has no length setting, so the app sends it a
reset on every track after the last step, and reads the length of a program or
older patch file from its first step where all four tracks reset (16 if there is
nothing in it). Track 1 controls the shared envelope gate. Tracks 2 and 4 can select
**Slew previous track**, applying the Prophet-style modulation-time curve to
tracks 1 and 3 respectively.

| Mode | Key reset | Envelope gate | Advance |
|---|---|---|---|
| Normal | Every key | Half step | Clock while a key is held |
| No Reset | No | Half step | Clock while a key is held |
| No Gate | Every key | Continuous held envelope | Clock while a key is held |
| No Gate / No Reset | No | Continuous held envelope | Clock while a key is held |
| Key Step | No | Per note | One step per Note On |

Key reset takes all four tracks back to step 1 on each new key, whether or not
other keys are held. In Key Step a key plays the next step even after every key
was released. Changing program rewinds the sequence in every mode.

While the arpeggiator is on, the four modes that follow the clock are disabled:
their tracks modulate nothing and do not gate the envelopes. Key Step runs, and
each arpeggiator note plays the next step, a rest on track 1 silencing that
note. The Rev2 manual only says that the arpeggiator disables the sequencer. Key
Step is inferred from the factory programs: all 26 layers that use both are in
that mode.

The four track outputs are also available as modulation sources Seq1–Seq4.
Direct oscillator-frequency destinations use exactly half a semitone per raw
step. MIDI Start/Stop never controls the gated sequencer; external Timing Clock
still advances it.

## Timing

The arpeggiator and both sequencers share the same allocation-free step-clock
implementation. It supports the patch BPM, all Clock Divide settings, external
24-PPQN MIDI clock, phase-preserving tempo changes, and straight/half/full swing.
Internal clocks continue across patch-content replacement. Starting playback
with Start resets the poly playback position; changing a running program swaps
sequence content without resetting transport phase.

## Desktop editor

Open the **Sequencer** tab. Layer A/B selection follows the main edit layer. The
grids scroll horizontally at narrow window widths. The poly grid shows one
column per step of the Length, with the lane number spanning its Event and
Velocity rows. The selected edit position header is written as `[ 02 ]`. During
playback, the active header uses the theme selection color and the grid scrolls
to keep that position visible. It holds still while the pointer is pressed on it
and while a cell is being edited.

The Parameters and Sequencer views render the same full-width **Layers** and
**Sequencer** bars above their scrolling content. The Parameters view also has a
**Patches** bar for load, save, send, and adjacent-program navigation. The Layers
bar is the only layer selector. The Sequencer bar contains BPM and Clock Divide,
a segmented Gated/Polyphonic Type selector, and a one-based
`Position [<] [value] [>]` edit/record cursor. Polyphonic type shows equal-width
Play/Stop and Record controls; Gated type replaces them with the Mode selector.
Position state is independent for each layer and sequencer type. The Sequencer
view's **Steps** bar, above the poly grid, has the Length knob, **Clear cursor
step**, which empties all six lanes at the cursor, and **Clear poly
sequence...**, which keeps the Length. The gated grid has its own **Steps** bar
with the Length knob and **Clear gated sequence...**, which keeps the Length.

### Editing cells

An Event cell takes a note (`C5` is MIDI 60; `C#5`, `Db5` and MIDI numbers work
too), `=` for a tie or `-` for a rest. A note needs its octave, otherwise the
cell keeps its old value. A Velocity cell takes `1`-`127` and is enabled only
under a pitched note. A new note gets velocity 127; replacing a note keeps its
velocity. Empty cells show nothing. Notes and velocities can also be changed by
dragging them.

- Enter, or leaving the cell in any other way, applies it. Escape discards it.
- Up and Down apply the cell and select the one above or below, skipping
  disabled cells.
- On a selected cell, Backspace clears the whole step (all six lanes) at once,
  and Delete clears only that lane, note and velocity.
  While typing they delete characters; a cell left empty is cleared.

### Keys

| Key | Action | Tabs |
|---|---|---|
| Space | Play or stop the polyphonic sequencer | Parameters, Sequencer, Settings |
| Left, Right | Move Position, wrapping at the end | Parameters, Sequencer |
| Backspace | Clear the step at Position: poly lanes become empty, gated tracks rest (`-`) unless they already reset there | Sequencer |

While a cell or text field is being edited, these keys act on its text. Space
does nothing to the gated sequencer, which has no transport. The Analysis window
has its own Space.

Bulk clears require a second confirmation. They enter the bounded audio queue as
one command; MIDI output resynchronizes the complete edit buffer. All ordinary
cell edits use typed sequence updates, participate in native patch dirty/save
state, and work without a Daisy connected. Loading and saving an untouched
program is lossless.

## Current exclusions

Sequencer pedal/audio-input triggering and transmission of generated sequencer
notes as MIDI output are not implemented. Swing ratios and slew timing use the
documented project defaults pending optional side-by-side hardware calibration.
