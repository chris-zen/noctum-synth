# Noctum semantics

What the parameters and tools mean, in the units the engine uses. Read this
before choosing values. `describe_synth` returns the same rules as a compact
`semantics` object; recipes are in `synth://guide/sound-design`.

Where this says "undefined" or "not exposed", the synth has no such control.

## Note names

- C3 = middle C = MIDI 60. MCP names run from C-2 (MIDI 0) to G8 (MIDI 127).
  The split point, the play controls, the pattern editor and the analysis views
  use the same names.
- Only the note under the app's Cutoff knob names the audio frequency the
  usual way (440 Hz is A4), so it shows one octave higher than an MCP name.
- A name written in the common C4 = 60 convention lands one octave high. Pass
  MIDI numbers when unsure; every reply includes them.
- `osc1_frequency` and `osc2_frequency` (0–120, shown C0–C10 on the knob) are
  a panel index, not a MIDI note name. 24 plays the key's own pitch, 36 is one
  octave up, 12 one octave down.
- These names follow the Rev2 manual text. None was checked against a Rev2
  display.

## Layers and volume

- A program has layers A and B.
  - `normal`: only the selected layer sounds.
  - `stack`: both layers sound on every key.
  - `split`: layer A plays below the split point, layer B from it up.
- `edit_layer` is the layer the app's knobs show. In `normal` mode it is also
  the only audible layer. In `stack` and `split` both layers are audible
  whatever it is.
- A tool call without `layer` acts on the layer selected in the app, with
  these exceptions: `init_patch` resets the whole program, both layers, while
  `get_patch` and `sequencer_transport` cover every audible layer.
- `program_volume` is a per-layer parameter, saved with the patch.
- `master_volume` (in `set_layer_setup`) is the app's output volume. It is not
  saved with the patch, and `render_preview` does not apply it.
- The output limiter sits before `master_volume`. If a render reports the
  limiter engaged, lower `program_volume` or the oscillator levels; lowering
  `master_volume` never stops it.

## Modulation

There are two kinds of route.

- **Direct routes** are ordinary parameters: `lfoN_destination` with
  `lfoN_depth`, and `aux_eg_destination` with `aux_eg_amount`.
- **Matrix routes** are `set_modulation` slots 1–8, plus the dedicated
  mod_wheel, pressure, breath, velocity and footswitch slots. The amount is
  -1..1, and the signal is source × amount × the destination's full scale.

Depth scales:

| Destination | Route | Full scale | Examples |
| --- | --- | --- | --- |
| Osc 1/2/All Freq | matrix, Env 3 | 63.5 semitones (5.29 octaves) | 0.02 ≈ 1.27 semitones, 0.19 ≈ 1 octave |
| Osc 1/2/All Freq | direct LFO | 15.875 semitones | 0.03 ≈ 0.5 semitone, 0.76 ≈ 1 octave |
| Filter Cutoff | matrix, direct LFO, Env 3 | 127 semitones | 0.08 ≈ 10 semitones, 0.1 = 12.7, 0.5 = 63.5 |
| Filter Cutoff | `filter_env_amount`, `filter_velocity` | 158.75 semitones | 0.08 = 12.7 semitones, 0.5 ≈ 79.4 |
| LFO 1–4/All Freq | any | 4 octaves of rate | ignored while that LFO is clock-synced |
| Attack, decay, release times | any | 127 Rev2 panel steps | the whole knob |
| Everything else | any | added to the 0..1 parameter | 1.0 covers its whole range |

- Cutoff modulation is in semitones, not Hz. `lfoN_depth` is not a
  percentage: 0.1 on Filter Cutoff with a Triangle moves the cutoff 12.7
  semitones each way.
- `lfoN_depth` is unipolar (0..1) and cannot invert. To invert an LFO, leave
  `lfoN_destination` Off and add a matrix route from that LFO with a negative
  amount. Keep `lfoN_depth` above 0: it scales the LFO before every route, so
  the result is depth × amount × full scale.
- `aux_eg_amount` is bipolar (-1..1). A negative amount inverts envelope 3.
- FX Mix, FX Param 1 and FX Param 2 are averaged over the voices, because the
  effect is shared by the layer.

Sources:

| Source | Range | Notes |
| --- | --- | --- |
| Off | 0 | no signal |
| Seq 1–4 | 0..1 from gated tracks, -1..1 from other parameter rows | value of the first four parameter rows of the selected pattern; zero without such a row |
| LFO 1–4 | -1..1 or 0..1 | already scaled by `lfoN_depth`; zero while that depth is 0 |
| Env LPF, Env VCA, Env 3 | 0..1 | envelope level |
| Pitch Bend | -1..1 | wheel position |
| Mod Wheel, Pressure, Breath, Foot Pedal, Expression Pedal | 0..1 | controller position |
| Velocity | 0..1 | note velocity |
| Note Number | 0..1 | MIDI note / 128 |
| DC | 1 | constant, for a fixed offset |
| Noise | 0 | **not implemented: always zero** |
| Audio Out | 0 | **not implemented: always zero** |

## LFOs

- There are four. The free-running rate is 0.022–500 Hz.
- Waveforms at depth 1:

  | Waveform | Polarity | Cycle |
  | --- | --- | --- |
  | Triangle | bipolar, -1..1 | Starts at 0, rises to 1, falls to -1, returns to 0 |
  | Saw | unipolar, 0..1 | Starts at 0 and rises to 1, then jumps back |
  | Reverse Saw | unipolar, 0..1 | Starts at 1 and falls to 0, then jumps back |
  | Square | unipolar, 0 or 1 | 1 for the first half of the cycle, then 0 |
  | Sample & Hold | bipolar, -1..1 | a new random value once per cycle |

- A unipolar waveform only pushes the destination one way. Saw on Filter
  Cutoff opens the filter from the set cutoff and snaps back; Reverse Saw
  starts fully open and closes down to the set cutoff.
- `lfoN_depth` scales the LFO output before the direct route and before any
  matrix route that uses the LFO. At 0 both are silent.
- `lfoN_key_sync` is on by default. Every note-on restarts that voice's LFO at
  the start of its cycle. Sequencer and arpeggiator steps are note-ons, so
  they restart it too.
- With key sync off the LFO keeps running while the synth is silent. It is
  not aligned to the sequencer or transport start, and there is no start-phase
  control.
- `lfoN_clock_sync` replaces `lfoN_rate` with `lfoN_sync_division`. A step is
  one `clock_divide` step at the layer `bpm`. The labels count steps per
  cycle, so a larger number is slower:

  | Label | Cycles per step | | Label | Cycles per step |
  | --- | --- | --- | --- | --- |
  | 32 Steps | 1/32 | | 1 Step | 1 |
  | 16 Steps | 1/16 | | 2/3 Step | 1.5 |
  | 8 Steps | 1/8 | | 1/2 Step | 2 |
  | 6 Steps | 1/6 | | 1/3 Step | 3 |
  | 4 Steps | 1/4 | | 1/4 Step | 4 |
  | 3 Steps | 1/3 | | 1/6 Step | 6 |
  | 2 Steps | 1/2 | | 1/8 Step | 8 |
  | 1.5 Steps | 2/3 | | 1/16 Step | 16 |

  "32 Steps" is one cycle every 32 steps. "1/16 Step" is 16 cycles per step.

## Filter and oscillators

- `filter_cutoff` is in Hz. Everything that modulates it (envelope, key track,
  LFOs, matrix) works in semitones.
- `filter_key_track` counts from MIDI note 0, not from middle C. At 1 the
  cutoff rises one semitone per note, so middle C (MIDI 60) plays 5 octaves
  (32×) above `filter_cutoff`. Lower the cutoff when you raise the tracking:
  at 1, 8.18 Hz follows the played note.
- With `filter_poles` "4 Pole" the filter starts to self-oscillate at
  `filter_resonance` about 0.71. Above that it sings at the cutoff pitch.
- `hard_sync` restarts oscillator 1 every time oscillator 2 starts a cycle.
  Oscillator 2 is the master and sets the pitch you hear from oscillator 1.
  - It needs `osc2_enabled` true and is ignored while oscillator 2 is off.
  - For the classic sync sweep, tune oscillator 1 above oscillator 2 and move
    `osc1_frequency`, or modulate "Osc 1 Freq".
  - Oscillator 2 itself sounds only as far as `osc_mix` lets it.
- `osc2_enabled` is false in the init patch and `osc_mix` is 0 (oscillator 1
  only). Turn it on and raise `osc_mix` (0.5 = equal). With `osc2_frequency`
  left at 24 it doubles oscillator 1 in unison, so detune it or move it an
  octave.
- `osc_slop` is random pitch drift per voice. `analog_drift` is a hidden alias
  of it.
- `vca_drive` is hidden and does nothing. It is not a sound-design control.

## Effects

- Each layer has one effect, chosen by `effect_type` and switched by
  `effect_enabled`. Switching it on or off, or changing the type, fades the
  wet signal over 10 ms; mix and both params move smoothly (5 ms).
- `effect_mix` is a dry/wet crossfade, not a send level: 0 is dry only, 1 is
  wet only. No algorithm's wet signal has the dry sound in it, so values
  above 0.5 thin the direct sound. The phasers and flangers make their
  notches by interfering with the dry sound, so they are deepest at 0.5. The
  crossfade has equal power (at 0.5 dry and wet are both at 0.71), except for
  Distortion and HP Filter, which cross linearly (both at 0.5).
- `effect_clock_sync` changes only the three delays. It does nothing for the
  chorus, phasers, flangers, reverb, ring mod, distortion or HP filter.
- With `effect_clock_sync` off, `effect_param1` 0..1 is a delay time of 1 to
  1000 ms.
- With it on, `effect_param1` is rounded to the nearest tenth and picks a
  length in beats (quarter notes at the layer `bpm`; `clock_divide` does not
  matter). A length over 1 s is halved until it fits.

  | effect_param1 | Beats | At 120 BPM |
  | --- | --- | --- |
  | 0.0 | 4 | 1.0 s (2 s halved) |
  | 0.1 | 3 | 0.75 s (1.5 s halved) |
  | 0.2 | 2 | 1.0 s |
  | 0.3 | 1.5 | 0.75 s |
  | 0.4 | 1 | 0.5 s |
  | 0.5 | 4/3 | 0.667 s |
  | 0.6 | 0.75 | 0.375 s |
  | 0.7 | 0.5 | 0.25 s |
  | 0.8 | 1/3 | 0.167 s |
  | 0.9 | 0.375 | 0.188 s |
  | 1.0 | 0.25 | 0.125 s |

- For the three delays `effect_param2` is feedback.

| Effect | effect_param1 | effect_param2 | Character |
| --- | --- | --- | --- |
| Delay Mono | delay time | feedback 0–0.85 | Clean feedback with no saturation, but it sums left and right to mono and puts the same echo on both channels, so it narrows a wide sound |
| DDL Stereo | delay time | feedback 0–0.85 | True stereo. The feedback goes through tanh at gain 1.4, so repeats distort; above about 0.84 they build up until the clipper holds them. A new delay time crossfades in over 35 ms with no pitch change |
| BBD | delay time | feedback 0–0.78 | True stereo, the same tanh feedback clipper, plus a fixed low-pass that darkens every repeat. A new delay time glides in and bends the repeats' pitch; an LFO up to about 8 Hz sweeps it smoothly |
| Chorus | rate 0.05–7.55 Hz | depth 1–13 ms around an 18 ms delay, scaled down above about 0.37 Hz | Right channel a quarter cycle behind. The pitch swing stays within half a semitone. Wet is the delayed signal only; use mix about 0.5 |
| Phaser High, Low, Mst | sweep rate 0.03–5.53 Hz | sweep depth | Six all-pass stages; fixed feedback 0.82, 0.35 and 0.58. Wet is the all-pass output only; use mix about 0.5 |
| Flanger 1, 2 | rate 0.03–4.03 Hz | depth 0.2–2.9 ms either side of a 3 ms delay | Right channel half a cycle apart. Flanger 1 has feedback 0.72, Flanger 2 none. Wet is the delayed signal only; use mix about 0.5 |
| Reverb | decay: comb feedback 0.70–0.94 | tail low-pass 640–4160 Hz, higher is brighter | Input summed to mono; the tail is stereo |
| Ring Mod | carrier 20–2000 Hz, or 0.25–4.25× the lowest held note when tracking | 0.5 or more tracks the lowest held note | Multiplies the signal by a sine carrier |
| Distortion | drive: gain 1–41 into tanh | tone: low-pass 230–6630 Hz, higher is brighter | Antialiased soft clipping, then a one-pole low-pass |
| HP Filter | cutoff 20–12000 Hz, logarithmic | output gain 1–1.75× (not resonance) | One-pole high-pass |

Choosing a delay: Delay Mono for clean echoes when mono repeats are fine; DDL
Stereo to keep the stereo image, with less feedback and level for cleaner
repeats; BBD for dark, saturated repeats.

## Sequencers

- A layer plays patterns, drawn in the app or written with these tools. The
  tools write the two kinds that a Prophet Rev2 has. Each goes into a pattern of
  its own, and the selected pattern plays.
- A pattern that uses more than a Rev2 has still plays. `get_sequence` says so
  under `not_shown`, and no tool replaces it.
- Steps take the layer's `clock_divide` when they are written. Changing it later
  changes only the arpeggiator: write the sequence again for another rate.

### Polyphonic

- 1–64 steps of up to 6 notes. The loop ends after the last step written.
- Each note sounds for half a step, unless the next step is a tie.
- `{"tie": true}` holds the previous step's notes through this step.
- `{}` (no notes, no tie) is a rest. `get_sequence` shows a rest as
  `{"rest": true}`, but `set_sequence` has no `rest` field: write `{}`.
- Several notes in one step play together.
- The transport starts it and plays the notes as written. Keys sound on top and
  do not transpose it.
- `set_sequence` replaces the whole polyphonic sequence and selects its pattern.
- Sequencer notes never glide. `glide_enabled` affects played keys and
  arpeggios only.
- With `unison_enabled`, a step plays as one stacked voice. `key_mode` picks
  the root when the step holds several notes.
- The arpeggiator is bypassed while the polyphonic sequencer runs.

### Gated

- 4 tracks of up to 16 steps. Each track loops after its own last step.
- Values are 0–125, or `"rest"`. A value is unipolar: 125 is 1.0 at the
  destination. 0 is a real value, not a rest.
- A rest leaves the track's value where it was. On track 1 it also skips the
  envelope gate for that step.
- On Osc 1 Freq, Osc 2 Freq and Osc All Freq each unit is half a semitone: 14
  is 7 semitones, 24 is one octave, 48 is two.
- A destination is a modulation destination name, "Off", or "Slew". Slew is
  allowed on tracks 2 and 4 only. Track 2 then smooths track 1, and track 4
  smooths track 3; the slew track's step values set the glide time.
- It advances only while a key is held. In Key Step mode it moves one step per
  key press instead of following the clock.
- While the arpeggiator is on, only Key Step runs, one step per arpeggiator
  note. The other modes are disabled.
- `set_gated_sequence` replaces only the tracks it lists and selects their
  pattern.

| Mode | Restarts on each key | Gates the envelopes |
| --- | --- | --- |
| Normal | yes | yes, for half of each step |
| No Reset | no | yes |
| No Gate | yes | no, the keys do |
| No Gate No Reset | no | no |
| Key Step | no | yes, one step per key press |

## Patch library

- Patches live in folders, and a path is `Folder/Name`. `list_patches` with
  `folder` and `recursive: false` shows one level at a time.
- `Factory/` is read-only: save a variation under a path outside it.
- Ask before reorganizing the user's patches with `move_patch`. It and
  `delete_patch` never replace or erase a file; `delete_patch` takes only
  patches an AI created.

## Init patch

- `init_patch` keeps the patch name.
- Oscillator 1 is an enabled saw. Oscillator 2 is off, and `osc_mix`,
  `sub_osc_level` and `noise_level` are 0.
- The filter is fully open with no envelope amount. The amplifier envelope is
  organ-like, no LFO has depth, and the effect is off.
- Turn oscillator 2 on and raise `osc_mix` yourself.

## Renders and measurement

- `render_preview` renders in a private engine, not through the speakers.
- The envelope numbers (attack, decay, sustain, release) describe the whole
  render as one event. With `use_sequencer`, an arpeggio or several notes they
  are misleading: read the onsets, the rhythm and the spectrogram instead.
- `pitch` is one estimate for the loudest part. Chords, a loud sub oscillator,
  detune, hard sync and very short notes can fool it. Confirm with
  `strongest_partials` and the spectrogram.
- A stereo correlation near 1 means left and right carry the same signal.
  Delay Mono and the reverb input are mono by design, so check the effect
  before concluding that a patch is wide or narrow.
- For level advice see "Layers and volume" above.
