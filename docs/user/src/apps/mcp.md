# AI Sound Design (MCP)

The desktop app can run an embedded [Model Context Protocol](https://modelcontextprotocol.io)
server, so an AI client such as Claude Code can design sounds on the running
synth. You might ask, for example:

- "I need a pluck for Berlin-school music that I can use as the main melody."
- "I need a deep bass that gives energy and has some glide for interesting
  transitions."
- "Create a new patch called U10-Test1 for designing an electric piano sound."
- "Design a catchy sequence in E minor for my patch called U08-Brass2."
- "Create an interesting arpeggio for my current patch."

The tools work on the instrument that is [selected in the app](desktop.md#selecting-an-instrument):
see [Instruments](#instruments).

The client edits the live patch: the knobs move as it works, you can play the
result, and nothing is written to disk until the client calls `save_patch` (or `new_patch`, which saves at once). The AI
cannot hear the audio. Instead, it renders the patch offline and reads
measurements of the result, plus a spectrogram image.

## Enabling the server

Start the app (`cargo run --release -p noctum-desktop`) and open
**Settings → MCP server (AI sound design)**:

| Setting | Default | Meaning |
|---|---|---|
| Enable MCP server | off | Starts or stops the server immediately; it also starts at launch while enabled. |
| Port | 7411 | TCP port of the endpoint `http://127.0.0.1:<port>/mcp`; 1024 or higher. |
| Access token | empty | When set, clients must send `Authorization: Bearer <token>`. It is hidden unless **Show** is on. **Generate** creates a random 32-character one and **Clear** removes it. |
| Longest render | 20 s | Upper bound for one `render_preview` (1 to 60 s). Longer requests are shortened. |
| Allow other computers on the network | off | Listens on all interfaces instead of loopback. Requires a token. |
| Allow the AI to overwrite existing patches | off | Off: the AI can create new patches and update the ones it has saved since the app started, but not replace others, nor move or rename patches it did not create. |

While the server is enabled, a change to the port, token, render length or
network access takes effect when you press **Apply changes**, which restarts
the server. The overwrite permission takes effect at once. The top of the panel
shows **Running on** with the listening address, **Stopped**, or **Not running**
with the reason below, such as a port already in use. **Retry** starts the server
again after such an error. Network access without a token cannot be applied.

## Connecting a client

Open **Connect an AI client** in the panel, pick the client and press **Copy**.
A hidden token is still copied in full. The snippets below are without a token.

Claude Code, run in a terminal:

```bash
claude mcp add --transport http noctum http://127.0.0.1:7411/mcp
```

Codex, in `~/.codex/config.toml`:

```toml
[mcp_servers.noctum]
url = "http://127.0.0.1:7411/mcp"
```

Gemini CLI, in `~/.gemini/settings.json`:

```json
{
  "mcpServers": {
    "noctum": {
      "httpUrl": "http://127.0.0.1:7411/mcp"
    }
  }
}
```

OpenCode, in `opencode.jsonc`:

```json
{
  "mcp": {
    "servers": {
      "noctum": {
        "type": "remote",
        "url": "http://127.0.0.1:7411/mcp",
        "oauth": false
      }
    }
  }
}
```

With a token, each snippet adds the `Authorization: Bearer <token>` header.
Another client needs to support MCP Streamable HTTP; give it the same URL and
header. The server identifies itself as `noctum-synth`.

By default the server only listens on `127.0.0.1` and accepts only local
`Host` headers, which protects against DNS rebinding. Allowing network access
removes the host check, so a token is mandatory.

## Instruments

There is one server with one list of tools, whichever instrument is selected.
`describe_synth` and `get_status` begin with the selected one and the others. The
parameters, the guides, the patches, the folders for captures and references, the buffers
and the attempts are the selected instrument's; those of another one are there again when
it is selected again.

| Tool | Arguments | Purpose |
|---|---|---|
| `select_instrument` | `instrument` | Selects another instrument, as the user does in the top bar, and answers once it plays. If its engine or the audio cannot start, the answer is the error and what is selected then. Clients are told to use it only when the user asks for it, since it ends the sound that plays. |

After the user selected another instrument, the next call of each connected client is
refused once and does nothing: "The user selected Selkie. Call describe_synth". So a client does
not edit an instrument that it does not know. `describe_synth`, `get_status` and
`select_instrument` are not refused, since their answers tell it. While the audio starts
with the other engine, calls wait.

The tables below describe the tools for Hesper, and so do the names and depths in the
descriptions that clients get. On [Selkie](../instruments/selkie/overview.md):

- There are [1, 2 or 4 layers](../instruments/selkie/desktop.md#layers), named `"1"` to `"4"` in `layer`.
  `set_layer_setup` takes `layers`, `zones` (keys, channel, level, pan, transpose and a saved
  `patch` for a layer), `edit_layer` and `master_volume`; a layer mode, a split point or a
  filter model is refused.
- `set_sequence` writes one note a step. `set_gated_sequence` takes no `mode`, up to 64
  steps, and as `destination` the key of a parameter that a pattern can move, which
  `describe_synth` lists; its tracks play together with the notes, with no key held.
  Notes that these tools cannot show stay: `set_sequence` then writes a new pattern.
- `set_modulation` takes slots 1–8 with a `source`. None has a fixed source.
- `scope: "tone"` removes the patterns and turns the arpeggiator off.
- `describe_synth` has the parameter groups `exciter`, `resonator`, `play`, `lfo`,
  `envelope`, `arpeggiator`, `clock`, `delay`, `reverb` and `modulation`, and its rules
  as one text under `semantics`.

On [Talos](../instruments/talos/overview.md):

- There are no layers, modulation routes or arpeggiator, and the tools for them are refused.
  `set_layer_setup` takes `master_volume` only.
- The notes of `play_note`, `render_preview` and `set_sequence` are those of the voices. A
  step of `set_sequence` has any number of them and no ties, and up to 64 steps.
- `set_gated_sequence` works as on Selkie, with the keys that `describe_synth` lists.
- `describe_synth` has the parameter groups `voice_1` to `voice_8`, `clock`, `kit`, `delay`
  and `reverb`, and under `models` the factory sounds of each model.

## Tools

Notes are MIDI numbers or names, with **C3 = middle C = MIDI 60**, as on the
Prophet keyboard. This is one octave below the common C4 = 60 convention, so a
name read with that convention lands an octave high; MIDI numbers are
unambiguous, and replies that name a note include its number. See
[Note names](../../developers/instruments/hesper/calibrations.html#note-names).

A `layer` argument is `"A"` or `"B"`. When it is omitted, most tools act on the
layer selected in the app. `get_patch` and `sequencer_transport` then cover
every audible layer, and `init_patch` resets the whole program.

Optional arguments are marked with `?`.

### Reading and editing the sound

| Tool | Arguments | Purpose |
|---|---|---|
| `describe_synth` | `groups?` | Parameter catalogue (key, group, range and unit or choices, default, meaning), the `semantics` rules (see below), modulation sources and destinations, dedicated slots, layer modes and filter models. With `groups`, only those parameter groups. |
| `get_patch` | `layer?`, `groups?` | The live program: name, modified flag, layer mode, split point, parameters and active modulation routes. With `groups`, only those parameters and no modulation. |
| `set_params` | `params`, `layer?` | Sets parameters by key; values may be numbers, booleans or choice labels. Out-of-range numbers are clamped, and the reply lists stored values and which were clamped. An unknown key or label changes nothing. |
| `set_layer_setup` | `mode?`, `split_point?`, `edit_layer?`, `filter_model?`, `master_volume?`, and for Selkie `layers?`, `zones?` | Layer mode (`normal`, `stack`, `split`), split point, edited layer, filter model and the app's output volume. |
| `init_patch` | `layer?` | Resets the program or one layer to the init sound, keeping the name. |
| `get_modulation` | `layer?` | Active modulation routes. |
| `set_modulation` | `slot`, `destination`, `amount`, `source?`, `layer?` | Sets mod-matrix slot 1–8, or a dedicated slot (`mod_wheel`, `pressure`, `breath`, `velocity`, `footswitch`), which needs no `source`. `amount` is -1 to 1. |
| `clear_modulation` | `slot`, `layer?` | Turns one slot off. |

The parameter groups are `oscillator_1`, `oscillator_2`, `mixer`, `voicing`,
`filter`, `filter_envelope`, `amplifier`, `amp_envelope`, `aux_envelope`,
`lfo_1` to `lfo_4`, `effects`, `clock` and `arpeggiator`.

### Buffers

A buffer is a working copy of a sound that the live synth does not hear. The
AI opens one for a round of work, edits and renders it, and applies it when it
is ready, so the user's sound changes once and not on every edit.

| Tool | Arguments | Purpose |
|---|---|---|
| `new_buffer` | `from?`, `scope?` | Opens a buffer and returns its id (`buf1`, ...). `from` is `"current"` (default), `"init"` or a saved patch name. `scope` is `"program"` (default) or `"tone"`, which starts without patterns and with the arpeggiators off. |
| `apply_buffer` | `buffer`, `label?` | Replaces the live sound with the buffer. The app's [history](desktop.md#history) records one entry with `label` and keeps the sound it replaced. The buffer stays open. |

`set_params`, `set_modulation`, `clear_modulation`, `set_layer_setup`,
`init_patch`, `get_patch`, `get_modulation`, `set_arpeggiator`, `set_sequence`,
`set_gated_sequence`, `clear_sequence` and `get_sequence` take an optional
`buffer`. `render_preview` and `compare` take a buffer id as `source`.
`save_patch` with a `buffer` and a `name` writes it as a preset without
touching the live sound or the loaded patch name. Playing notes and the
transport work on the live synth only.

At most 8 buffers are open; opening another drops the one unused the longest.
A buffer is lost after 30 minutes unused or when the app closes.

### Patches

| Tool | Arguments | Purpose |
|---|---|---|
| `list_patches` | `filter?`, `folder?`, `recursive?` | The patch paths in `folder` (the whole library by default) containing `filter`, ignoring case, at most 200 per reply, and the folders there with their patch counts. `recursive: false` lists one level only. |
| `load_patch` | `name` | Loads a stored patch, discarding unsaved edits. `name` is its path, or the bare name if only one patch has it. |
| `new_patch` | `name`, `from?`, `scope?` | Writes a named patch file at once, from the init sound (`"init"`, default) or the current one (`"current"`). `scope: "tone"` first removes the patterns and turns the arpeggiators off, so the preset holds the sound only; the live sound changes too. |
| `save_patch` | `name?`, `overwrite?` | Saves the current sound, by default under the loaded name. |
| `create_folder` | `path` | Makes a folder, and its parents. |
| `move_patch` | `from`, `to` | Moves or renames a patch or a folder. `to` is the new path, or a folder ending in `/` to move into; a `from` ending in `/` means the folder. |
| `delete_patch` | `name` | Moves a patch an AI created to the trash. |

Patches are kept in folders, and a `name` to save under may be `Folder/Name`.
Missing folders are made. A name may hold spaces; one that cannot be a file
name, such as one with `:` or `?`, is refused. `Factory/` is read-only unless **Edit factory patches** is ticked in the app. Replacing any other existing
patch needs both `overwrite: true` and the overwrite setting, except for patches
saved over MCP since the app started. Moving or renaming a patch the AI did not
create, or a folder holding one, needs the overwrite setting too. No move
replaces anything, and nothing is erased: the user restores deleted patches from
the app's [trash](desktop.md#managing-patches).

### Arpeggiator and sequences

These tools write the two kinds of sequence that a Rev2 has. Each goes into a
[pattern](../features/sequencer.md#rev2-sequences) of its own. They
neither change nor replace a pattern that a Rev2 cannot play; `get_sequence` lists
those under `not_shown`. Steps take the clock divide at the time they are written.

| Tool | Arguments | Purpose |
|---|---|---|
| `set_arpeggiator` | `enabled?`, `mode?`, `octaves?` (1–3), `repeats?` (1–3), `hold?`, `bpm?`, `clock_divide?`, `layer?` | Configures the arpeggiator in one call. |
| `set_sequence` | `steps`, `bpm?`, `clock_divide?`, `layer?` | Replaces the polyphonic sequence with 1–64 steps, which becomes its length. A step is `notes` (up to 6) with `velocity?` or per-note `velocities?`, `{"tie": true}`, or `{}` for a rest. |
| `set_gated_sequence` | `tracks`, `mode?`, `layer?` | Replaces the listed gated tracks. Each has `track` (1–4), `destination` and `steps` (up to 16 values 0–125 or `"rest"`). The sequence length becomes that of the longest track. |
| `get_sequence` | `layer?` | Both sequences of a layer, its tempo and its patterns. |
| `clear_sequence` | `sequencer`, `layer?` | Empties the `"polyphonic"` or `"gated"` sequence. |
| `sequencer_transport` | `action`, `layer?` | `"start"` or `"stop"` playback in the app. |

### Listening and rendering

| Tool | Arguments | Purpose |
|---|---|---|
| `play_note` | `notes`, `velocity?`, `duration_ms?` | Plays 1–16 notes through the speakers for the user (default 800 ms, at most 10 s). They also end when the server stops. |
| `all_notes_off` | none | Silences every note. On the MIDI output, pedals, wheels and a forwarded Start end too. |
| `render_preview` | `source?`, `notes?`, `use_sequencer?`, `duration_s?`, `mod_wheel?`, `aftertouch?`, `spectrogram?`, `save_wav?` | Offline render with measurements and a spectrogram (see below). |

### Matching a recording

These tools reproduce a recorded sound. The sound must play alone: one note, a
stem or a solo line. Chords and full mixes give unreliable notes. Nothing here
changes the live synth.

| Tool | Arguments | Purpose |
|---|---|---|
| `load_reference` | `path`, `start?`, `end?` | Loads part of a WAV file (at most 30 s) and listens to it. A bare name is looked up in the app's `references` folder. Returns its notes, tempo and tuning. |
| `transcribe` | `reference?`, `notes?` | The reference's notes: pitch, start, held length, level, confidence. Notes the transcription doubts carry a `doubtful` reason. Pass `notes` to correct them; later comparisons play the corrected notes. |
| `describe_audio` | `reference?`, `note?`, `sections?`, `spectrogram?` | One note in numbers: envelope, pitch, harmonics over time, spectrum, brightness. |
| `compare` | `reference?`, `source?`, `label?`, `velocity?`, `spectrogram?`, `include_notes?`, `leave_out_notes?`, `min_confidence?`, `all_notes?` | Plays the reference's notes on a patch or [buffer](#buffers) offline and compares. Returns a score 0-100, a distance per aspect and up to five differences with controls to try. |
| `list_attempts` | `reference?`, `between?`, `listen?` | The attempts and their scores. With `between: [a, b]`: the parameters that differ, and how attack time, spectral centroid, upper-harmonic share and crest factor moved, each marked toward or away from the reference. With `listen`, also writes the reference and both attempts as WAV files in `references/compare/`, at the reference's loudness, with the raw peak and RMS of each. Only the newest eight attempts keep their audio. |
| `apply_attempt` | `attempt` | Loads an attempt's patch into the live synth. |

`compare` leaves out notes the transcription doubts: more than 19 semitones
from the line's median, pitch confidence below 0.7, or shorter than 60 ms. The
note before a left-out one keeps sounding through its time. The reply's
`transcription` block lists what was left out and why, so the score is read as
covering the notes compared. `include_notes` and `leave_out_notes` take indices
or ranges such as `"3-5"`, `min_confidence` replaces the 0.7 limit and
`all_notes` compares everything. Notes you pass to `transcribe` are never doubted.

The `match_sound` prompt walks a client through this.

## Resources and prompts

| Resource | Content |
|---|---|
| `synth://guide/semantics` | What the parameters and tools mean, as text. |
| `synth://guide/sound-design` | Recipes for plucks, basses, electric pianos, brass, pads, arpeggios and sequences, and how to read a render. |
| `synth://parameters` | The parameter catalogue as JSON. |
| `synth://patch/current` | The live program as JSON. |

| Prompt | Arguments | Task |
|---|---|---|
| `design_sound` | `brief`, `patch_name?` | Design a sound from a description, checking it with renders. |
| `design_sequence` | `description`, `patch_name?` | Write a polyphonic sequence. |
| `design_arpeggio` | `description?` | Create an arpeggio for the current patch. |
| `match_sound` | `file`, `start?`, `end?` | Reproduce a recorded sound, comparing renders with it. |

The resources are about the instrument that is selected when they are read.

The server also sends instructions at connection time with the suggested
workflow and the points that are easiest to get wrong. They name no instrument.

Edits go through the same code paths as the knobs. If a MIDI output is
selected, they are also sent to it (NRPN for single edits, a Program Edit Buffer
SysEx when a whole program is loaded or many parameters change at once), so
connected Rev2 hardware follows along. Selkie's hardware gets a controller for each
parameter that [has one](../instruments/selkie/midi.md#driving-a-selkie-micro-from-the-app), and nothing for the rest.

## Semantics

A client cannot read the synth's source, so the server states the rules that
are easy to guess wrong. `describe_synth` returns them as a `semantics` object
with a `version`, and `synth://guide/semantics` has the same rules as text.
For the Prophet Rev2 they cover:

- **note names and layers**: middle C is `C3` (MIDI 60); what `normal`, `stack` and `split` play;
  `program_volume` (per layer, saved) against `master_volume` (the app's
  output);
- **modulation**: direct LFO and Env 3 routes against matrix routes, and the
  depth scales. Full depth is 127 semitones on the filter cutoff (158.75
  from the filter envelope), 63.5
  semitones on oscillator pitch from the matrix, and 15.875 semitones from a
  direct LFO. Each source lists its range, and `Noise` and `Audio Out` are
  marked unsupported because they always produce zero;
- **LFOs**: which waveforms are bipolar or unipolar and where each starts,
  key sync, free running, and the clock-sync divisions;
- **filter and oscillators**: self-oscillation, and hard sync (oscillator 2
  restarts oscillator 1 and must be enabled);
- **effects**: what `effect_param1` and `effect_param2` do per algorithm, the
  synced delay divisions, and how the three delays differ (mono summing,
  saturating feedback);
- **patterns and sequencers**: which pattern a tool writes and which one plays,
  half-step gates, ties and rests, and the gated sequence's values, pitch scale,
  Slew and modes;
- **init patch** values, and how to read a **render**.

The numbers that the engine crates (`noctum-core`, `noctum-hesper`) export are read from them. The others restate
private constants of the DSP code and are checked by tests in `noctum-desktop-hesper`.

## Render feedback

`render_preview` plays the current patch, or a named stored patch, in a
private engine, so it never interrupts live playback. It uses the app's filter
model, oversampling, source engine, BLEP method and sample
rate, but not the master volume. `source` names a stored patch. Each entry of
`notes` has `note`, `velocity?`, `start_s?` and `length_s?`; without `notes` it
holds MIDI 60 for one second. `mod_wheel?` and `aftertouch?` (0 to 1) are held for the
whole render. With `use_sequencer: true` it starts the
sequencers, with no default note. The length defaults to the notes plus a 1.5 s
tail (at least 6 s with the sequencer), up to **Longest render**; at most 256
notes are accepted. `spectrogram: false` leaves out the image. The reply
reports:

- **levels**: peak and RMS dBFS, crest factor, DC offset, clipping and
  non-finite samples, whether the output limiter engaged;
- **envelope**: time to peak, 10–90 % attack, decay to −12 dB, sustain level
  relative to the peak, release to −40 dB, and a 24-point level outline;
- **spectrum**: centroid, 85 % rolloff, flatness, energy per band (sub to
  air), and the strongest partials;
- **pitch** of the loudest part and, per detected **onset**, its time and
  pitch, plus rhythm (mean interval and its spread);
- **stereo** correlation, side-to-mid ratio and balance, and
  **amplitude modulation** rate and depth while notes are held;
- a **spectrogram**: a PNG with time from left to right and a logarithmic
  frequency axis from 30 Hz at the bottom to 20 kHz at the top.

With `save_wav: true` the render is also written as a 32-bit float WAV to a
`captures` folder next to the `patches` folder (see
[Where files are kept](desktop.md#where-files-are-kept)). Only the newest
20 captures are kept.

## Limits

- Tool calls are applied by the app's UI thread each frame. A minimized
  window may be throttled by the OS, and calls that wait more than 5 seconds
  report that the app did not respond.
- The server applies requests in arrival order, so two clients editing at
  once take turns.
- There is no tool to delete folders, or patches the AI did not create.
