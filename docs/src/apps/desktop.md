# Application: Development Harness

Noctum (`synth-desktop`) is the desktop development harness for the synthesizer: one
window for every instrument: the Prophet Rev2 and [Chimera](chimera.md). It is for
auditioning patches, testing MIDI behavior, selecting devices, and watching
real-time analysis while the engine evolves. It is deliberately not positioned
as the end-user product or a reusable host SDK.

The application uses `eframe` and `egui` for its UI, CPAL for real-time audio,
and `midir` for MIDI input and output. It saves patch and settings state between
runs and shows live voice and timing status. A setting in the config file that
this build cannot read, such as a filter model added by a newer build, falls
back to its default for the run, is reported on the console, and is written
back unchanged when the config is saved. So is one it does not know at all.

## Main views

The bar at the top is the same on every view. It has the name of the instrument, which
opens the list to [select another](#selecting-an-instrument), the views Sound, Sequencer
and Settings, and what you may need on any of them. An instrument without a sequencer has
no such view.

- **Analysis** opens and closes the analysis window.
- **Stop All** ends every note, in the app and on the MIDI output.
- **Keys** plays notes from the
  [computer keyboard](#playing-from-the-computer-keyboard).
- **Master** is the volume. A change also goes to the MIDI output, and a volume that
  comes in by MIDI moves it. The app starts with the volume that was last set.
- **Off / Synth / Ext / Both** chooses what the speakers play: nothing, the synth,
  the audio input, or both. The hardware on the MIDI output keeps its volume.

The bar at the bottom shows how many voices sound and how long the audio callback
takes.

- **Sound** is the sound-design view: oscillators, filter, envelopes, LFOs,
  modulation and effects. Use it to audition and shape patches
  while the engine is running. It also exposes a **Patches** bar for program
  load/save/send, layer mode (Normal, Stack, or Split), and sequencer transport
  shared with the Sequencer view.
- **Sequencer** is for writing, recording and playing the patterns of a layer.
  [Sequencers](../instruments/prophet-rev2/sequencers.md#desktop-editor)
  describes the editor and its keys.
- **Settings** configures how the harness talks to the outside world: MIDI,
  audio devices, sample rate, and host preferences. Start here when wiring
  controllers, a Rev2-compatible device, or comparing hardware audio against
  the software engine.
- **Analysis** is a detached viewport for spectrum and signal inspection (see
  below). Its open state and geometry are restored between runs.

### Selecting an instrument

One instrument plays at a time. Selecting another ends every note, on the MIDI output too,
closes that output and starts the audio again with the other engine, on the same devices.
That takes a fraction of a second, in which nothing plays. Then the MIDI inputs and the
computer keyboard play the new one, and its own MIDI output opens and gets its patch.

Each instrument keeps its patch with unsaved edits, its history and its place in the
patch browser. The devices, the inputs, the master volume and the source are the same for
all. The app opens with the instrument that was selected last.

If an engine cannot start, the one from before goes on, and the bar at the bottom says why
until you try again.

### History

The **History** button in the Patches bar opens a list of the states the
program has been in, newest first, with who made each change (you, or the AI
through a named MCP tool). Click an entry to go back to it; Cmd/Ctrl+Z and
Cmd/Ctrl+Shift+Z step one entry back or forward. The list shows four entries and scrolls. Going
back deletes nothing: the next change is added at the end, and the entries
after the one you went back to stay in the list.

Changes that continue the previous one merge into it: the same values moved
again by the same side within ten seconds, such as a knob drag. A change of
other values, a change by the other side, a pause or a loaded patch starts a
new entry. The label of a merged entry shows the first and the latest value.
Right-click an entry to keep it for good or to name it. The list keeps the
latest 200 unstarred entries and is saved between runs in `history.json`.

A patch passed by in the browser, or with ◀ ▶, enters the history only once you
edit it or stop on it (close the browser, or rest three seconds after an arrow).

### Patches bar and browser

The bar shows the loaded patch and its folder. ◀ ▶ step through the list it was
picked from, or through its folder. **Save** writes over your own patch; for a
factory or unsaved sound it opens **Save As**, which takes a name and a folder
and can create folders. **Init** starts from the init sound. **Send** sends the
program to the MIDI output.

If a save, **Send**, an import or something done to a patch or folder fails,
the bar says why, with the file or the MIDI port, until you try again or load a
patch.

Click the patch name, the arrow at the right end of the bar, or press
Cmd/Ctrl+O to open the browser under the bar. The path at its top shows where
you are; click any step to go back to it, or the house for the whole library.
The folders are on the left; the patches on the right are all those in the
current folder and below. Hover one to see its folder. **Search** looks for every
word in names and folder paths, there or everywhere; **Factory** and **User**
filter by origin. Drag the bottom edge of the frame to resize the browser.

Picking a patch loads it at once. The MIDI output receives it after you stay a
quarter of a second on it. **♪** plays a short note on each pick.

| Key | Does |
|---|---|
| Up, Down | Previous, next patch |
| Left, Right | Previous, next column |
| PgUp, PgDn | Previous, next page |
| Enter, or double-click | Close, keeping the patch |
| Esc | Close, going back to the sound from before |
| Cmd/Ctrl+F | Search |

While the browser is open these keys do not reach the sequencer. Typing in the
search box does not play notes.

#### Managing patches

Right-click a patch or a folder:

- **Rename** (or F2) edits the name in place. **Duplicate** copies beside the
  patch; factory patches offer **Duplicate to...**, which asks for a folder.
- **Move to...** asks for a folder. You can also drag patches or folders onto a
  folder or onto a step of the path.
- **Move to trash** (or Backspace) asks first. A notice then offers **Undo**, and
  **Trash**, below the folders of the whole library, restores later. The app
  never erases files.
- **Show in Finder** opens the file or folder in the system's file manager.

Cmd/Ctrl-click and Shift-click pick several patches to move, copy or trash
together. **+ New folder** makes a folder inside the current one. No name
replaces another: a move onto a taken name is refused, and a copy gets a
number. Factory content can only be copied.

### Playing from the computer keyboard

Turn on **Keys** in the top bar. It then plays on every view and
from the Analysis window. `A S D F G H J K L ;` are white keys starting at C,
and `W E T Y U O P` are the black keys. `Z`/`X` move down or up an octave and
`C`/`V` lower or raise the velocity; both can also be picked next to **Keys**.
Keys are read by position, so other keyboard languages keep the same shape.
Nothing plays while a text field has focus or while Cmd, Ctrl or Alt is held.

## Settings

The first part of Settings is the app's: MIDI ports and clock, audio devices and
sample rate, the optional MCP server that
lets an AI client design sounds (see [AI Sound Design](mcp.md)), and the theme.
Below it, under the name of the instrument, are the settings of that. The Prophet Rev2 has
Multi Mode, filter oversampling and voicing, the reverb algorithm, the modulation
rate (sample rate divided by 1 to 128) and the number of
[render threads](#render-threads).

Audio device and sample-rate changes apply at runtime with a brief
interruption; the current patch is reloaded afterward. An optional input can
be opened at the output sample rate and summed into the synth output, or used
only for Analysis comparison.

On an interface with more than two channels, the list beside the devices under
**Output Device** and **Input Device** chooses which stereo pair is played or
captured (1+2, 3+4, and so on). The synth plays only on the chosen output pair.
Each choice is saved per device. A mono input feeds both sides.

Each selected MIDI input has a channel picker (**All**, or **1** to **16**). The
synth plays notes, pitch bend, pressure, and controllers only from the chosen
channel, and **Forward** passes on only those; with All it listens on every channel.
SysEx patches and clock have no channel and are not filtered by it. Changing the
channel releases held notes.

**Patches** lets an input load programs: with a SysEx dump, or with
[Bank Select and Program Change](../instruments/prophet-rev2/midi-spec.md#program-change-on-the-desktop)
on its channel, which pick a patch from the Rev2 factory banks of the library.
**Control** has no effect on these. One undo brings back what a Program Change
replaced.

The selected MIDI output has a channel picker (**1** to **16**, default 1) on its
row. The output, its channel and its **Own Input** belong to the selected instrument: each
keeps its own, and only that of the selected one is open. Two instruments can use the same
port on different channels. Notes the app plays (computer keyboard, MCP), NRPN, and controller messages
to the output use that channel, and so do the messages an input forwards. SysEx
patch sends and Timing Clock are not channel messages and are unaffected.

**Forward** passes what an input plays on to the selected output. **Own Input** says
which input the synth on that output has of its own: the port where its keys and
knobs come in. Nothing from there is sent back to it, or it would play everything twice, so it has
no Forward. While none is chosen, the app takes an input with the same name as the
output, unless Forward is on for it. Choosing **None** keeps it at none: do that for an
interface with a keyboard on its input and the synth on its output, then turn on
Forward. From the own input of an instrument that is not selected, the app hears only
notes, pitch bend, pressure, the mod wheel and the sustain pedal: its keys play the
selected one, and its knobs change nothing.

| What comes in | The app hears it | Sent to the output with Forward on |
| --- | --- | --- |
| Notes, wheels, pressure, pedals, controllers, NRPN | With **Control** | Moved to the output's channel |
| Bank Select and Program Change | With **Patches** | Moved to the output's channel |
| The same, on a channel the input does not listen to | No | No |
| The same, in Multi Mode | From the two channels of the layers | Layer A's on the output's channel, layer B's on the next; after 16 comes 1 |
| SysEx | With **Patches** | Only what the selected instrument's hardware reads: for the Rev2 that of the Rev2 or the Prophet '08, for Chimera its own |
| Clock, Start, Continue and Stop | From the clock source, as Slave | From the clock source, unless the app is Master |
| Other system messages | No | As they are |
| Anything from the synth's own input | As above | No |

The app remembers what a forwarded key, pedal or wheel holds on the output. It ends
it there, with note offs, the pedal up, the wheels at rest and a Stop if a Start was
passed on, when the message that would do so can no longer arrive: on another output
or output channel, when Forward or the input is switched off, when its device goes
away, with **Stop All**, and when the app closes. A key that you or another input
still holds plays on when only one input is cut off.

**Multi Mode** plays each layer from its own channel: layer A from the channel
you pick, layer B from the next one, on every input. The channel pickers of the
inputs and the patch's layer mode have no effect while it is on. The computer
keyboard plays the layer being edited. A Program Change then loads only the layer
of its channel. The result is a mix of two patches, so it shows as modified and
Save asks for a new name. See
[Multi Mode](../instruments/prophet-rev2/midi-spec.md#multi-mode).

**MIDI Clock** can be Off, Slave, or Master. Master sends Timing Clock on the
selected MIDI output at 24 pulses per quarter note. Slave takes tempo from the
MIDI input marked as the clock source and shows the live effective BPM in the
Sequencer bar without overwriting the patch's local BPM; Off or Master restores
that editable local value.

**MIDI Output Clock**, which only the Rev2 has, configures a connected Rev2-compatible device through
global NRPN 4099. Off, Slave, and Slave No S/S are active; Master and Slave
Thru are future work and disabled for Daisy. Realtime messages can be used
locally, forwarded, or both. In harness Master mode, incoming realtime clock
is not forwarded, so a second clock stream cannot compete with the generated
one. The desired output mode and patch are replayed after output reconnection.

## Threading model

The user interface and MIDI callbacks do not manipulate the sound engine
directly. They write control events into a bounded `rtrb` ring buffer. The
CPAL audio callback drains those events, renders audio, and sends lightweight
feedback to the UI and analysis view. Parameter changes decoded from MIDI are
also copied into a second bounded queue. The UI drains that queue once per
frame to mirror the same value in its controls without sending it back to the
engine a second time.

A MIDI Program Change needs a file from the library. The MIDI callback passes it
to a thread of its own, which reads the patch and then sends it to both queues, so
notes keep playing meanwhile.

```mermaid
flowchart LR
    UI["egui parameter UI"]
    MIDI["MIDI input"]
    MIDIOut["MIDI output"]
    Queue["Control ring buffer"]
    UIQueue["MIDI-to-UI update ring buffer"]
    Audio["CPAL audio callback"]
    Engine["SynthEngine"]
    Feedback["Feedback capture"]
    Analysis["Analysis viewport"]

    UI --> Queue
    UI --> MIDIOut
    MIDI --> Queue
    MIDI --> UIQueue
    UIQueue --> UI
    Queue --> Audio
    Audio --> Engine
    Engine --> Audio
    Audio --> Feedback
    Feedback --> Analysis
```

### Render threads

The callback's thread belongs to the audio system. With more than one render
thread (**Settings > Prophet Rev2 > Render Threads**), it shares the voices and
effects of each period with threads of the app's own and waits until all are
done. The output is the same, bit for bit, whatever the number.

| Choice | Live sound |
|---|---|
| **Auto** | macOS: up to 3 threads, leaving two cores to the UI and the system. Elsewhere, or when macOS does not give the device's workgroup: 1 |
| **1 (serial)** | The callback renders alone |
| **2** to **4** | That many, on any system, as far as the machine has cores |

A change takes effect with **Apply changes**, which restarts the audio. The
renders of the [MCP tools](mcp.md) use the same setting; they have no deadline,
so Auto uses several threads there on every system.

The callback can only wait for threads that run when it does:

- **macOS**: the threads join the workgroup of the device's IO thread and take
  its time constraint. They need no permission. Threads cannot be pinned to
  cores. The workgroup is what matters: without it, two threads took longer
  than one.
- **Linux and Windows**: `cpal` runs the callback at normal priority unless its
  `realtime` feature is on, which this app does not set. The render threads
  have the same priority. Any busy program can then delay one of several
  threads as it can delay the one, so Auto stays at 1. Several threads by
  default need that feature, and the same promotion (`SCHED_FIFO` or RTKit,
  MMCSS on Windows) for the render threads.

Measured in the app on an M1 Max with the costliest patch
(`rev2::stress::Torture`, stacked layers), 512 frames at 48 kHz (10.67 ms), the
sequencer and analysis views drawing:

| Threads | Render average | Longest callback |
|---|---|---|
| 1 | 2.33 ms | 2.45 ms |
| 2, outside the workgroup | 3.07 ms | 3.64 ms |
| 2 | 1.21 ms | 1.44 ms |
| 3 (Auto) | 0.86 ms | 0.99 ms |
| 4 | 0.86 ms | 2.54 ms |

No callback was late in any row. With compilers and tests using every core for
two minutes, still none was late with 1 thread or Auto (longest 2.98 ms and
4.10 ms). Threads in the workgroup but without the time constraint made 6 of
5823 callbacks late, which is why they take both.

A light patch gains nothing. With four notes of the default patch the average
is about 1.4 ms either way, and the longest callback is 3.8 ms with Auto
against 1.9 ms with 1 thread: the cores clock down and the threads have to wake
up. The extra threads are room for heavy patches.

## Analysis window

Open the window with the **Analysis** button in the top bar. It is a
detached egui viewport with three tabs: Real Time, which every instrument has, and
two that are there while the Rev2 is selected. Only **Real Time** consumes live audio
from the engine; the design tabs render offline probes used while developing
DSP.

### Real Time

The audio callback publishes synchronized stereo blocks of synth output and,
when an input device is open in Settings, the captured input. Host callbacks
longer than the analysis block size are split into consecutive chunks so no
frames are truncated. Those blocks travel on a dedicated ring (separate from
metrics and sequencer feedback) so other UI traffic cannot starve the scope.
The Real Time tab drains those blocks and shows an oscilloscope and a spectrum
analyzer.

Both plots share a **Signal** selector:

| Button | Source |
|---|---|
| **I** | Audio input only |
| **O** | Synth output only |
| **I+O** | Both overlaid (input in warm colors, output in cool colors) |

Use this to compare hardware against the software reference: route the
hardware's audio into the selected input device, play the same patch (or MIDI)
on both, and switch **I** / **O** / **I+O** to inspect each signal alone or
together in time and frequency. Input capture for analysis does not require
hearing the input: the **Off / Synth / Ext / Both** selector next to **Master**
only chooses what the speakers play.

Oscilloscope controls cover trigger mode (Free / Auto / Normal / Single),
level-crossing or rest-to-activity triggering, acquisition length, timebase,
vertical range, and left / right / stereo traces. A held capture can be exported
as a 32-bit float WAV containing the currently visible traces. The spectrum
analyzer offers FFT size, window type, linear or log frequency axis, optional
peak hold, and left / right / sum channel selection. Hover readouts report
frequency, level, and nearest note.

### Osc Design

Offline oscillator workbench. It renders a chosen waveform (saw, saw+tri,
triangle, or pulse) with PolyBLEP or BLEP anti-aliasing, shape amount, MIDI
note, sample rate, and cycle count. The view shows the time-domain waveform
(zoom and pan) and its spectrum, with optional harmonic markers. **Live**
re-renders while controls change; **Render** forces a pass; **Save WAV**
exports the current buffer. This tab does not play through the main engine.

### Filter Design

Offline filter frequency-response probe. Choose filter model, cutoff,
resonance, poles, sample rate, and oversampling. The plot shows magnitude in
dB; optional smoothing and **Overlay all models** compare every model at the
current settings while only the selected model drives the live synth.
Selecting a model updates the engine filter type. **Live** refreshes as
parameters change; **Refresh** forces a new measurement. Self-oscillating
resonances use a sine-probe measurement instead of a small impulse.

## MIDI

The Rev2 MIDI handling (CC and NRPN input, SysEx program import, output
synchronisation) is described with the instrument, in
[MIDI Handling and Preset Import](../instruments/prophet-rev2/midi-handling.md), and
Chimera's with [its page](chimera.md#midi).

## Running it

```bash
cargo run --release -p synth-desktop
```

Pick devices in Settings after launch. Positional CLI filters (MIDI port, then
output and input device names) still work for scripting but are not the usual
path. A saved channel pair applies only when the argument is the full device
name; otherwise channels 1+2 are used.

```text
synth-desktop [--config <dir>] [midi-port] [audio-output-device] [audio-input-device]
```

## Where files are kept

The settings of the app are kept in `desktop.json` in the platform config folder:
audio devices, stereo pairs, sample rate, MIDI inputs and clock, the MIDI output of
each instrument, the MCP server with its access token, the master volume, the theme, and how the
window was left (the instrument, its place, the view, the source, **Keys** and the
analysis). Only
your user account can read the settings files.

The Rev2's own files are in a `prophet-rev2/` folder inside it: `config.json`
(Multi Mode, the engine choices, and how the patch browser and the design views
were left), the autosaved patch
(`patch.json`), saved patches (`patches/`), the history (`history.json`),
which patches the AI created (`library.json`), deleted patches (`trash/`)
and WAV captures from the MCP server (`captures/`). Those of Chimera are in `chimera/`,
with the controllers of its knobs in `config.json`.

A settings file that is damaged stops the app with a message that names it, and is
left as it is.

### Going back to an older build

Older builds had MIDI, the MCP server and the window in `prophet-rev2/config.json`.
The first start of this one copies them to `desktop.json` and leaves the old
entries where they are. From then on each side has its own: an older build starts
with the settings it had last, and what is changed there does not come over to this
one. The audio devices, the sample rate and the theme are the same for both.

An older build also takes out of `desktop.json` what it does not know. That is why
there is a copy, `desktop.backup.json`: what is missing in the one comes back from
the other. To start again from the defaults, delete both.

A folder that this build made from nothing has no old entries. An older build starts
there with its defaults, and does not keep how its analysis window was left.

Settings from before there were folders for instruments (one `config.json` at the
top) are not read; old patches can be moved into `prophet-rev2/` by hand.

### Patch folders

The folders under `patches/` are the patch library's folders; you can arrange
your own there as you like.

| Folder | Contents |
|---|---|
| `Factory/Prophet-Rev2/Bank 1`–`Bank 4` | Rev2 factory programs, read-only in the app |
| `Factory/Prophet-08/Bank 1`, `Bank 2` | Prophet '08 programs, read-only in the app |
| `Imports/` | Received programs that have no factory slot |

The first start after an update moves factory files that sit directly in
`patches/` into `Factory/`, and logs each move in `library-migration.json`.
Builds from before folders see only the files left at the top.

Factory patches are never written over; **Save As** makes a copy in a folder of
yours.

| OS | Config folder |
|---|---|
| macOS | `~/Library/Application Support/Noctum/` |
| Linux | `~/.config/noctum/` (under `$XDG_CONFIG_HOME` if set) |
| Windows | `C:\Users\<user>\AppData\Roaming\Noctum\config\` |

`--config <dir>` (or `--config=<dir>`) uses another folder instead, so several
copies of the app, such as one per git worktree, keep separate settings,
patches and captures.

```bash
cargo run --release -p synth-desktop -- --config /tmp/noctum-feature-a
```
