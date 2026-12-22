# Noctum sound-design guide

Noctum is a two-layer, Prophet Rev2-style virtual analog synth. Each layer has
two oscillators, a sub oscillator and noise, a 2/4-pole low-pass filter, and
three envelopes (filter, amplifier, Env 3). It also has four LFOs, an 8-slot
mod matrix, one effect, an arpeggiator and two sequencers. Parameter keys
below are the ones `set_params` takes. Check ranges with `describe_synth`.

The exact rules, with every table, are in `synth://guide/semantics`. This
guide repeats the ones that matter most and adds recipes.

## Semantics you must know

- **Note names.** C3 = middle C = MIDI 60 (names run C-2 to G8). A name
  written in the common C4 = 60 convention lands one octave high, so pass MIDI
  numbers when unsure. Only the app's sequencer grid shows MIDI 60 as C5;
  still say "C3" to the user.
- **Depths are not percentages.**
  - On Filter Cutoff, LFO depth and matrix amount are in semitones: 1.0 is 127
    semitones, so 0.08 is about 10 semitones and 0.5 is 63.5.
    `filter_env_amount` and `filter_velocity` reach further: 1.0 is 158.75
    semitones, so 0.5 is about 79.
  - On oscillator pitch, a direct LFO reaches 15.875 semitones at depth 1
    (0.76 is one octave). A matrix route reaches 63.5 semitones at amount 1
    (0.02 is vibrato).
- **LFO polarity and phase.**
  - Triangle and Sample & Hold are bipolar (-1..1). Saw, Reverse Saw and
    Square are unipolar (0..1).
  - Saw starts at 0 and rises. Reverse Saw starts at 1 and falls. Square is
    high for the first half of the cycle.
  - `lfoN_key_sync` is on by default and restarts the LFO on every note,
    including each sequencer step. With it off the LFO runs freely and is not
    aligned to the transport.
- **Effect clock sync.** `effect_clock_sync` only affects the three delays.
  `effect_mix` is a dry/wet crossfade, not a send level.
- **Sequencers.** Sequencer notes gate for half a step and never glide. The
  gated sequencer only advances while a key is held.
- **Init patch.** Oscillator 2 is off and `osc_mix` is 0. Enable it yourself.
- **Volume.** `program_volume` is the layer level saved with the patch.
  `master_volume` is the app's output volume and is not part of the patch.

## Working method

1. Read the brief and pick a starting point: `init_patch` (or `new_patch` when
   the user names the patch), or `load_patch` when they name an existing one.
2. Build the sound in a few `set_params` batches. Do the source first
   (oscillators and mixer), then the filter, then the envelopes, then
   movement (LFOs, mod matrix), and the effect last.
3. Call `render_preview` with notes that suit the role: a bass around E0-E1,
   a lead or pluck around C3-C4, chords for pads and keys. Check the
   numbers against the brief (see "Reading a render"). Adjust, then render
   again.
4. Let the user hear the sound with `play_note`, or with `sequencer_transport`
   for sequences.
5. Save the patch with `save_patch` when it is approved or was named.

## Building blocks

- **Oscillators.** `osc1_waveform`/`osc2_waveform` are Saw, Saw+Tri,
  Triangle or Pulse. `oscN_shape_mod` sets the pulse width (or the waveshape
  of the other waveforms). Oscillator 2 needs `osc2_enabled` true.
- **Pitch.** `oscN_frequency` is a panel index, not a note name: 24 means no
  transposition, 36 is an octave up and 12 an octave down. `oscN_fine_tune`
  is in cents; detuning osc 2 by +5 to +9 cents gives a classic thick sound.
- **Mixer.** `osc_mix` balances the two oscillators (0 = osc 1 only,
  0.5 = equal, 1 = osc 2 only). `sub_osc_level` adds weight an octave below
  osc 1. `noise_level` adds breath or attack noise.
- **Hard sync.** `hard_sync` restarts oscillator 1 every time oscillator 2
  starts a cycle, so oscillator 2 is the master and sets the pitch. It needs
  `osc2_enabled`. Tune oscillator 1 above oscillator 2 and sweep
  `osc1_frequency` (or modulate "Osc 1 Freq") for the classic sync sound.
- **Filter.** `filter_cutoff` is in Hz. `filter_resonance` runs 0-1; the
  4-pole filter self-oscillates from about 0.71. `filter_poles` is "2 Pole"
  (softer, brighter) or "4 Pole" (fat, classic). `filter_env_amount` (-1..1)
  sets how far the filter envelope opens it. With `filter_key_track` at 1,
  brightness stays even across the keyboard, but tracking counts from MIDI
  note 0: at 1, middle C plays 5 octaves above `filter_cutoff`, so set the
  cutoff much lower.
- **Envelopes.** Each envelope has `*_eg_attack`, `*_eg_decay`,
  `*_eg_sustain` and `*_eg_release` (times in seconds, sustain 0-1), plus
  `*_eg_delay`. The prefixes are `filter_eg_`, `amp_eg_` and `aux_eg_`.
- **Velocity.** `filter_velocity` and `amp_velocity` make the sound respond
  to how hard keys are played.
- **Glide.** `glide_enabled`, with the per-oscillator amount in
  `osc1_glide`/`osc2_glide`. With `glide_mode` "Fixed Time Auto" or
  "Fixed Rate Auto", it glides only when notes overlap (legato). Glide works
  on played keys and arpeggios, not on sequencer notes.
- **Mono and unison.** Set `unison_enabled` true with `unison_mode`
  "1 Voice" for a mono synth, or more voices for a stacked lead or bass.
  `unison_detune` is in cents, and `key_mode` sets note priority. With
  "Last / Retrig", the envelopes restart on every note.
- **Stereo.** `pan_spread` widens polyphonic and unison voices.

## Modulation

There are two kinds of route.

- **Direct routes** are parameters.
  - `lfoN_destination` with `lfoN_depth`. The depth is unipolar (0..1): it
    cannot invert.
  - `aux_eg_destination` with `aux_eg_amount`. The amount is bipolar (-1..1),
    so a negative value inverts envelope 3.
- **Matrix routes** come from `set_modulation`: slots 1-8, plus the dedicated
  mod_wheel, pressure, breath, velocity and footswitch slots. The amount is
  -1..1.

Things to get right:

- **Inverting an LFO.** Leave `lfoN_destination` Off and add a matrix route
  from that LFO with a negative amount. Keep `lfoN_depth` above 0, because it
  scales the LFO before every route. The result is depth × amount × the
  destination's full scale.
- **Unipolar shapes push one way.** A Saw on Filter Cutoff opens the filter
  from the set cutoff. A Reverse Saw starts fully open and closes down to it.
  Use Triangle to move both ways around the cutoff.
- **Vibrato.** `lfo1_destination` "Osc All Freq", Triangle, depth 0.01-0.03
  (0.16-0.48 semitones each way).
- **Filter movement.** Depth 0.03-0.08 on "Filter Cutoff" is 4-10 semitones,
  which is plenty for a slow sweep.
- **Silent sources.** "Noise" and "Audio Out" always produce zero. "Off" is
  zero and "DC" is a constant 1. "Seq 1"-"Seq 4" only carry a signal while
  the gated sequencer is selected.
- **LFO clock sync.** `lfoN_clock_sync` uses `lfoN_sync_division`. The labels
  count clock steps per cycle: "32 Steps" is one cycle every 32 steps (slow),
  "1/16 Step" is 16 cycles per step (fast).

## Effects

Each layer has one effect. `effect_mix` crossfades dry to wet: at 1 only the
effect is heard. No effect's wet signal has the dry sound in it, so stay at or
below 0.5. Phasers and flangers need the dry sound for their notches and are
deepest at 0.5. Every effect but Distortion and HP Filter crosses with equal
power, so it keeps its level in the middle of the range.

| Effect | effect_param1 | effect_param2 | Character |
| --- | --- | --- | --- |
| Delay Mono | delay time | feedback | Clean repeats, but left and right are summed to mono |
| DDL Stereo | delay time | feedback | True stereo; the feedback is soft-clipped, so repeats distort |
| BBD | delay time | feedback | True stereo; soft-clipped and darker on every repeat; time changes bend the pitch |
| Chorus | rate 0.05-7.55 Hz | depth 1-13 ms, less at fast rates | Stereo, right channel a quarter cycle behind |
| Phaser High, Low, Mst | sweep rate 0.03-5.53 Hz | sweep depth | Fixed feedback 0.82, 0.35, 0.58 |
| Flanger 1, 2 | rate 0.03-4.03 Hz | depth 0.2-2.9 ms | Flanger 1 has feedback, Flanger 2 none |
| Reverb | decay | brightness of the tail | Mono-summed input, stereo tail |
| Ring Mod | carrier pitch | 0.5 or more tracks the lowest held note | Sine carrier, 20-2000 Hz when not tracking |
| Distortion | drive | tone | Soft clipping, then a low-pass |
| HP Filter | cutoff 20-12000 Hz | output gain 1-1.75× | Not resonance |

Delay time:

- With `effect_clock_sync` off, `effect_param1` 0..1 is 1-1000 ms.
- With it on, `effect_param1` is rounded to the nearest tenth and picks a
  length in beats at the layer `bpm`:

  | effect_param1 | 0.0 | 0.1 | 0.2 | 0.3 | 0.4 | 0.5 | 0.6 | 0.7 | 0.8 | 0.9 | 1.0 |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | Beats | 4 | 3 | 2 | 1.5 | 1 | 4/3 | 0.75 | 0.5 | 1/3 | 0.375 | 0.25 |

  0.6 is a dotted eighth, 0.7 an eighth and 1.0 a sixteenth. A length over
  1 s is halved until it fits.
- `effect_clock_sync` does nothing for the other effects.

Choosing a delay:

- **Delay Mono** when the repeats must stay clean. It narrows a wide patch,
  because it sums the input to mono.
- **DDL Stereo** to keep the stereo image. Its feedback is soft-clipped, so
  long, loud repeats distort. Above `effect_param2` about 0.84 the repeats
  build up instead of dying away.
- **BBD** for dark, saturated repeats that sit behind the
  dry sound.

## Recipes (starting points; always render and adjust)

**Berlin-school pluck (sequenced lead melody).**
- Source: saw on osc 1. Set `osc2_enabled` true with osc 2 as a pulse
  (`osc2_shape_mod` about 0.3), +6 cents, `osc_mix` 0.4.
- Filter: 4-pole, `filter_cutoff` 300-600 Hz, `filter_resonance` 0.3-0.5,
  `filter_env_amount` 0.5-0.65.
- Filter envelope: attack 0.001, decay 0.15-0.3, sustain 0, release 0.2.
- Amp envelope: attack 0.001, decay 0.4-0.6, sustain 0.2, release 0.3.
- Movement: LFO 1 on "Filter Cutoff", Triangle, rate 0.1-0.3 Hz, depth
  0.03-0.06 (4-8 semitones each way). Set `lfo1_key_sync` false, or every
  sequencer step restarts the LFO and the sweep never happens.
- Delay: `effect_clock_sync` true, `effect_param1` 0.6 (dotted eighth),
  `effect_param2` 0.4-0.5, `effect_mix` 0.25-0.35.
  - Delay Mono gives the clean, precise echoes of the style, in mono.
  - DDL Stereo keeps the stereo image but saturates the repeats; keep the
    feedback lower.
- Target: attack under 10 ms, decay to -12 dB within 0.3 s, centroid
  falling quickly after each onset.

**Deep, energetic bass with glide.**
- Voicing: mono (`unison_enabled` true, `unison_mode` "1 Voice",
  `key_mode` "Last Note"). Use `glide_enabled` true with `glide_mode`
  "Fixed Time Auto" and `osc1_glide`/`osc2_glide` 0.1-0.25, so the glide
  happens only on legato transitions.
- Source: saw on osc 1, plus either `sub_osc_level` 0.5-0.8, or
  `osc2_enabled` true with a pulse an octave down (`osc2_frequency` 12) and
  `osc_mix` 0.4.
- Filter: 4-pole, cutoff 150-400 Hz, resonance 0.2-0.35,
  `filter_env_amount` 0.3-0.5. Filter envelope: decay 0.2-0.4, sustain
  0.2-0.3.
- Amp envelope: fast attack, sustain 0.8-1.
- Target: most energy in the sub and bass bands, a pitch reading on the
  played note (E0 ≈ 41 Hz), and a clear onset on each note.
- Render overlapping notes (each note's start before the previous note's
  end) to verify the glide. A sequence cannot show it: sequencer notes do not
  glide.

**Electric piano (tine/Rhodes-like).**
- Source: triangle on osc 1. Set `osc2_enabled` true with a triangle or
  Saw+Tri an octave up (`osc2_frequency` 36) at a low level (`osc_mix`
  about 0.25).
- Filter: 2-pole, cutoff 1.5-3 kHz, `filter_velocity` 0.4, a small
  envelope amount.
- Amp envelope: attack 0.002, decay 1.5-3, sustain 0, release 0.4;
  `amp_velocity` 0.6.
- Movement: Chorus at `effect_mix` 0.3-0.5, or a phaser at mix 0.3.
- Target: bell-like attack transient, partials at 1× and 2×, no sustain
  plateau.

**Brass.**
- Source: two saws (`osc2_enabled` true, `osc_mix` 0.5), ±5-8 cents.
- Filter: 4-pole, cutoff 600-1200 Hz.
- Filter envelope: attack 0.05-0.12, decay 0.3, sustain 0.6; envelope
  amount 0.4.
- Amp envelope: attack 0.03-0.08, sustain 0.9.

**Pads.**
- Source: two detuned saws (`osc2_enabled` true, `osc_mix` 0.5), with
  `pan_spread` 0.6.
- Envelopes: amp attack 0.5-2 s and release 1.5-3 s; slow filter envelope.
- Movement: an LFO on "Filter Cutoff" at depth 0.03-0.08, or on a shape mod
  destination.
- Effect: Reverb (its input is mono; the tail is stereo) or Chorus.

## Arpeggios

- The arpeggiator plays the keys being held.
  - In `render_preview`, give a chord whose notes overlap (for example
    E2, G2 and B2 held for 4 s).
  - For the user, use `play_note` with a chord and a long `duration_ms`.
- `set_arpeggiator` sets mode (Up, Down, Up/Down, Assign, Random), octaves
  (1-3), repeats (1-3), hold, `bpm` and `clock_divide` ("1/8", "1/16",
  "1/16 Trip"…).
- Interesting results come from Up/Down over 2 octaves, 1/16 against a slow
  free-running filter LFO (`lfoN_key_sync` false), or repeats 2 with a short
  decay.
- Arpeggio notes glide when `glide_enabled` is on.
- The arpeggiator is bypassed while the polyphonic sequencer runs.

## Sequencers

### Polyphonic (`set_sequence`)

- 1-64 steps of up to 6 notes. `set_sequence` replaces the whole sequence.
- Pitches are relative to key 60, so write them as the notes you want to
  hear and start the transport, or hold C3 (MIDI 60).
- Rests: `{}`. Ties: `{"tie": true}`. Chords: several notes in one step.
  `get_sequence` shows a rest as `{"rest": true}`; write it back as `{}`.
- Each note gates for half a step, so short steps with a pluck sound
  staccato. A tie holds the note through the next step.
- Sequencer notes do not glide, even with `glide_enabled` on. For slides,
  play the notes as overlapping keys instead.
- With unison on, a step plays as one stacked voice.
- In a key such as E minor (E F# G A B C D):
  - stay mostly on chord tones (E G B);
  - use the 5th (B) and 7th (D) as tension;
  - resolve to E at the end of the phrase;
  - repeat a 2-bar motif with a small variation in the second bar.
- 16 steps at 1/16 make one bar.

### Gated (`set_gated_sequence`)

- Four tracks of up to 16 values, 0-125 or `"rest"`. 125 is full scale and
  0 is a value, not a rest. Only the listed tracks are replaced.
- A rest keeps the previous value. On track 1 it also skips the envelope gate.
- Track 1 gates the envelopes for half of each step (in Normal, No Reset and
  Key Step modes).
- On "Osc 1 Freq", "Osc 2 Freq" and "Osc All Freq" one unit is half a
  semitone: 14 is 7 semitones, 24 is an octave, 48 is two octaves.
- "Slew" is a destination for tracks 2 and 4 only. Track 2 then smooths
  track 1, and track 4 smooths track 3.
- It advances only while a key is held, so hold a note in `render_preview`.
  In Key Step mode it moves one step per key press.

## Reading a render

- **Levels.** Peak below -1 dBFS and no clipped samples. If the output
  limiter engaged, the layers are too hot: lower `program_volume` or the
  oscillator levels. `master_volume` comes after the limiter and is not used
  by the render, so changing it does not help.
- **Envelope.** Use `attack_10_90_s`, `decay_to_minus_12db_s`,
  `sustain_level_db_rel_peak` and `release_to_minus_40db_s` as rough guides:

  | Sound | Attack | Sustain | Release |
  | --- | --- | --- | --- |
  | Plucks | under 0.01 s | below -20 dB | — |
  | Pads | above 0.3 s | — | above 1 s |

  These numbers describe the whole render as one event. They are only
  meaningful for a single note or chord. With `use_sequencer: true`, an
  arpeggio or several notes, ignore them and read the onsets instead.
- **Spectrum.**
  - `centroid_hz`: dark basses sit below 300 Hz, bright leads above
    1.5 kHz.
  - `flatness`: tonal sounds read near 0, noisy ones near 1.
  - `band_energy_percent` shows where the weight is.
  - `strongest_partials` shows the harmonic structure.
- **Pitch.** `pitch.note` and `cents_off` confirm the tuning and the
  oscillator transposition. It is one estimate for the loudest part: chords,
  a loud sub oscillator, detune, hard sync and very short notes can fool it.
  Confirm with `strongest_partials` and the spectrogram.
- **Onsets.** Use them to check arpeggios, sequences and rhythm: the onset
  pitches should match the written notes, and the mean onset interval should
  match the step length.
- **Stereo.** A correlation near 1 means left and right are the same. Delay
  Mono and the reverb input are mono by design, so check the effect before
  judging the width of the patch.
- **Spectrogram.** Bright horizontal lines are partials. Vertical edges are
  onsets, and a sweeping band is filter movement.

## Matching a recording

- Check the notes first (`transcribe`); a wrong note costs more score than any parameter. A slow-attack sound can look like two notes.
- Work in a buffer and `compare` with `source` set to it. Scores compare only against the same reference and only over the notes compared: read `transcription.left_out`.
- Change a few related parameters per attempt, then `list_attempts` with `between` to see whether attack, centroid, upper harmonics and crest moved toward the reference.
- Fix timing and envelope shape before brightness, and brightness before small harmonic differences.
- Ask the user to listen (`apply_buffer`, or `list_attempts` with `listen`) before the last tweaks; the numbers do not hear.
