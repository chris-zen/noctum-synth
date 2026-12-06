# AI Sound Design (MCP)

`synth-app` can run an embedded [Model Context Protocol](https://modelcontextprotocol.io)
server, so an AI client such as Claude Code or Claude Desktop can design sounds
on the running synth. You might ask, for example:

- "I need a pluck for Berlin-school music that I can use as the main melody."
- "I need a deep bass that gives energy and has some glide for interesting
  transitions."
- "Create a new patch called U10-Test1 for designing an electric piano sound."
- "Design a catchy sequence in E minor for my patch called U08-Brass2."
- "Create an interesting arpeggio for my current patch."

The client edits the live patch: the knobs move as it works, you can play the
result, and nothing is saved until the client calls `save_patch`. The AI
cannot hear the audio. Instead, it renders the patch offline and reads
measurements of the result, plus a spectrogram image.

## Enabling the server

Open **Settings → MCP server (AI sound design)**:

| Setting | Default | Meaning |
|---|---|---|
| Enable MCP server | off | Starts the server immediately; it also starts at launch while enabled. |
| Port | 7411 | TCP port of the endpoint `http://127.0.0.1:<port>/mcp`. |
| Access token | empty | When set, clients must send `Authorization: Bearer <token>`. **Generate** creates a random one. |
| Longest render | 20 s | Upper bound for one `render_preview` (at most 60 s). |
| Allow other computers on the network | off | Listens on all interfaces instead of loopback. Requires a token. |
| Allow the AI to overwrite existing patches | off | Off: the AI can create new patches and update the ones it created in this session, but not replace others. |

Changes to the other settings apply when you press **Apply
changes**. The status line shows the address the server is running on, or an
error such as a port already in use. The panel also shows a ready-made
command, with a **Copy** button, to connect Claude Code:

```bash
claude mcp add --transport http noctum http://127.0.0.1:7411/mcp
```

With a token, the command adds `--header "Authorization: Bearer <token>"`.

By default the server only listens on `127.0.0.1` and accepts only local
`Host` headers, which protects against DNS rebinding. Allowing network access
removes the host check, so a token is mandatory.

## Tools

All tools that take a `layer` accept `"A"` or `"B"`. Without one, they act on
the layer selected in the app. Notes are MIDI numbers or names, with
**C3 = middle C = MIDI 60**, as on the Prophet keyboard. This is one octave
below the common C4 = 60 convention, so a name read with that convention lands
an octave high; MIDI numbers are unambiguous, and replies always include them.
The app's sequencer grid is the exception: it numbers notes as the Rev2
sequencer does, so the same note 60 reads C5 there. See
[Note names](appendix/rev2-calibrations.md#note-names).

| Tool | Purpose |
|---|---|
| `describe_synth` | Parameter catalogue (key, group, range and unit or choices, default, meaning), the `semantics` rules (see below), modulation sources and destinations, layer modes, filter models. |
| `get_patch` | The live program: name, modified flag, layer mode, split point, every parameter and active modulation route. |
| `set_params` | Sets any parameters by key; values may be numbers, booleans or choice labels. Out-of-range values are clamped, and the reply lists stored values and which were clamped. |
| `set_layer_setup` | Layer mode (normal, stack, split), split point, edited layer, filter model, master volume. |
| `init_patch` | Resets the program or one layer to the init sound. |
| `list_patches`, `load_patch` | Browse and load stored patches. |
| `new_patch` | Creates and saves a named patch from the init or the current sound. |
| `save_patch` | Saves the current sound. Factory names (`F1`–`F6`) are refused. |
| `get_modulation`, `set_modulation`, `clear_modulation` | Mod-matrix slots 1–8 and the dedicated mod wheel, pressure, breath, velocity and footswitch routes. |
| `set_arpeggiator` | Arpeggiator mode, octaves, repeats, hold, tempo and clock division in one call. |
| `set_sequence` | Writes the polyphonic sequence as steps of notes, ties and rests; the loop ends after the last step. |
| `set_gated_sequence` | Writes gated-sequencer tracks (values 0–125 or rest, with a destination per track). |
| `get_sequence`, `clear_sequence` | Read or empty a layer's sequences. |
| `sequencer_transport` | Starts or stops playback in the app. |
| `play_note`, `all_notes_off` | Plays notes through the speakers for the user to hear. |
| `render_preview` | Offline render with measurements and a spectrogram (see below). |

The server also offers these resources:

- `synth://guide/semantics`: what the parameters and tools mean, as text;
- `synth://guide/sound-design`: recipes for plucks, basses, electric pianos,
  brass, pads, arpeggios and sequences, and how to read a render;
- `synth://parameters`;
- `synth://patch/current`.

It also offers three prompts: `design_sound`, `design_sequence` and
`design_arpeggio`.

Edits go through the same code paths as the knobs. If a MIDI output is
selected, they are also echoed to it as NRPN, so connected Rev2 hardware
follows along.

## Semantics

A client cannot read the synth's source, so the server states the rules that
are easy to guess wrong. `describe_synth` returns them as a `semantics` object
with a `version`, and `synth://guide/semantics` has the same rules as text.
They cover:

- **note names and layers**: middle C is `C3` (MIDI 60), and only the
  sequencer grid shows it as `C5`; what `normal`, `stack` and `split` play;
  `program_volume` (per layer, saved) against `master_volume` (the app's
  output);
- **modulation**: direct LFO and Env 3 routes against matrix routes, and the
  depth scales. Full depth is 127 semitones on the filter cutoff, 63.5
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
- **sequencers**: half-step gates, ties and rests, no glide on sequenced
  notes, and the gated sequencer's values, pitch scale, Slew and modes;
- **init patch** values, and how to read a **render**.

The numbers that `synth-core` exports are read from it. The others restate
private constants of the DSP code and are checked by tests in `synth-app`.

## Render feedback

`render_preview` plays the current patch, or a named stored patch, in a
private engine. It uses the app's filter model, oversampling, oscillator
engine, wavetable bank and sample rate, so it never interrupts live playback.
It can play timed notes, start the sequencers, or both. The reply reports:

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
`captures` folder next to the `patches` folder. Only the newest 20 captures
are kept.

## Limits

- Tool calls are applied by the app's UI thread each frame. A minimized
  window may be throttled by the OS, and calls that wait more than 5 seconds
  report that the app did not respond.
- The server applies requests in arrival order, so two clients editing at
  once take turns.
- There is no tool to delete patches.
