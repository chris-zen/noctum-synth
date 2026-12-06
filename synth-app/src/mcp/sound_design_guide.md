# Noctum sound-design guide

Noctum is a two-layer, Prophet Rev2-style virtual analog synth. Each layer has
two oscillators, a sub oscillator, and noise, plus a 2/4-pole low-pass filter
and three envelopes (filter, amplifier, Env 3). It also has four LFOs, an
8-slot mod matrix, one effect, an arpeggiator and two sequencers. Parameter
keys below are the ones `set_params` takes. Check ranges with
`describe_synth`.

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
  of the other waveforms).
- **Pitch.** `oscN_frequency` is a note index; 24 means no transposition, so
  36 is an octave up and 12 an octave down. `oscN_fine_tune` is in cents;
  detuning osc 2 by +5 to +9 cents gives a classic thick sound.
- **Mixer.** `osc_mix` balances the two oscillators (0 = osc 1 only,
  0.5 = equal, 1 = osc 2 only). `sub_osc_level` adds weight an octave below
  osc 1. `noise_level` adds breath or attack noise.
- **Filter.** `filter_cutoff` is in Hz. `filter_resonance` runs 0-1.
  `filter_poles` is "2 Pole" (softer, brighter) or "4 Pole" (fat, classic).
  `filter_env_amount` (-1..1) sets how far the filter envelope opens it.
  With `filter_key_track` at 1, brightness stays even across the keyboard.
- **Envelopes.** Each envelope has `*_eg_attack`, `*_eg_decay`,
  `*_eg_sustain` and `*_eg_release` (times in seconds, sustain 0-1), plus
  `*_eg_delay`. The prefixes are `filter_eg_`, `amp_eg_` and `aux_eg_`.
- **Env 3.** Choose its target with `aux_eg_destination` and its depth with
  `aux_eg_amount`.
- **Velocity.** `filter_velocity` and `amp_velocity` make the sound respond
  to how hard keys are played.
- **Glide.** `glide_enabled`, with the per-oscillator time in
  `osc1_glide`/`osc2_glide`. With `glide_mode` "Fixed Time Auto" or
  "Fixed Rate Auto", it glides only when notes overlap (legato).
- **Mono and unison.** Set `unison_enabled` true with `unison_mode`
  "1 Voice" for a mono synth, or more voices for a stacked lead or bass.
  `unison_detune` is in cents, and `key_mode` sets note priority. With
  "Last / Retrig", the envelopes restart on every note.
- **LFOs.** `lfoN_rate` (Hz) or `lfoN_clock_sync` with
  `lfoN_sync_division`. `lfoN_depth` sets the amount and `lfoN_destination`
  the target, by modulation destination name. `lfoN_key_sync` restarts the
  LFO on each note.
- **Mod matrix.** `set_modulation` takes slots 1-8 plus dedicated
  mod_wheel/pressure/velocity slots. Pitch destinations are very sensitive:
  ±0.02 gives vibrato depth.
- **Effect.** `effect_enabled`, `effect_type`, `effect_mix`,
  `effect_param1`/`effect_param2` and `effect_clock_sync`. The types are
  delays (Delay Mono, DDL Stereo, Bucket Brigade Delay), Chorus, phasers,
  flangers, Reverb, Ring Mod, Distortion and HP Filter.
- **Stereo.** `pan_spread` widens polyphonic and unison voices.

## Recipes (starting points; always render and adjust)

**Berlin-school pluck (sequenced lead melody).**
- Source: saw on osc 1, plus osc 2 as a pulse (`osc2_shape_mod` about 0.3),
  +6 cents, `osc_mix` 0.4.
- Filter: 4-pole, `filter_cutoff` 300-600 Hz, `filter_resonance` 0.3-0.5,
  `filter_env_amount` 0.6-0.8.
- Filter envelope: attack 0.001, decay 0.15-0.3, sustain 0, release 0.2.
- Amp envelope: attack 0.001, decay 0.4-0.6, sustain 0.2, release 0.3.
- Effect: DDL Stereo or Bucket Brigade Delay synced to tempo, mix 0.25-0.35.
- A slow LFO on "Filter Cutoff" (rate 0.1-0.3 Hz, small depth) keeps a
  repeating sequence moving.
- Target: attack under 10 ms, decay to -12 dB within 0.3 s, centroid
  falling quickly after each onset.

**Deep, energetic bass with glide.**
- Voicing: mono (`unison_enabled` true, `unison_mode` "1 Voice",
  `key_mode` "Last Note"). Use `glide_enabled` true with `glide_mode`
  "Fixed Time Auto" and `osc1_glide`/`osc2_glide` 0.1-0.25, so the glide
  happens only on legato transitions.
- Source: saw plus pulse, osc 2 an octave down (`osc2_frequency` 12) or
  `sub_osc_level` 0.5-0.8.
- Filter: 4-pole, cutoff 150-400 Hz, resonance 0.2-0.35,
  `filter_env_amount` 0.4-0.6. Filter envelope: decay 0.2-0.4, sustain
  0.2-0.3.
- Amp envelope: fast attack, sustain 0.8-1.
- Target: most energy in the sub and bass bands, a pitch reading on the
  played note (E0 ≈ 41 Hz), and a clear onset on each note.
- Render overlapping notes (each note's start before the previous note's
  end) to verify the glide.

**Electric piano (tine/Rhodes-like).**
- Source: triangle on osc 1, plus osc 2 as a triangle or Saw+Tri, an octave
  up (`osc2_frequency` 36) at a low level (`osc_mix` about 0.25).
- Filter: 2-pole, cutoff 1.5-3 kHz, `filter_velocity` 0.5, a small
  envelope amount.
- Amp envelope: attack 0.002, decay 1.5-3, sustain 0, release 0.4;
  `amp_velocity` 0.6.
- Movement: Chorus or a phaser at mix 0.3, or LFO 1 on "Pan" with a slow
  triangle for a tremolo.
- Target: bell-like attack transient, partials at 1× and 2×, no sustain
  plateau.

**Brass.**
- Source: two saws, ±5-8 cents.
- Filter: 4-pole, cutoff 600-1200 Hz.
- Filter envelope: attack 0.05-0.12, decay 0.3, sustain 0.6; envelope
  amount 0.5.
- Amp envelope: attack 0.03-0.08, sustain 0.9.

**Pads.**
- Source: two detuned saws, with `pan_spread` 0.6.
- Envelopes: amp attack 0.5-2 s and release 1.5-3 s; slow filter envelope.
- Movement: an LFO on cutoff or shape mod.
- Effect: Reverb or chorus.

## Arpeggios

- The arpeggiator plays the keys being held.
  - In `render_preview`, give a chord whose notes overlap (for example
    E2, G2 and B2 held for 4 s).
  - For the user, use `play_note` with a chord and a long `duration_ms`.
- `set_arpeggiator` sets mode (Up, Down, Up/Down, Assign, Random), octaves
  (1-3), repeats (1-3), hold, `bpm` and `clock_divide` ("1/8", "1/16",
  "1/16 Trip"…).
- Interesting results come from Up/Down over 2 octaves, 1/16 against a slow
  filter LFO, or repeats 2 with a short decay.
- The arpeggiator is bypassed while the polyphonic sequencer runs.

## Sequences

- Pitches are relative to key 60, so write them as the notes you want to
  hear and start the transport, or hold C3 (MIDI 60).
- Rests: `{}`. Ties: `{"tie": true}`. Chords: several notes in one step.
- Each note gates for half a step, so short steps with a pluck sound
  staccato, and ties make longer notes.
- In a key such as E minor (E F# G A B C D):
  - stay mostly on chord tones (E G B);
  - use the 5th (B) and 7th (D) as tension;
  - resolve to E at the end of the phrase;
  - repeat a 2-bar motif with a small variation in the second bar.
- 16 steps at 1/16 make one bar.
- Check a render with `use_sequencer: true`: the onset pitches should match
  the written notes, and the mean onset interval should match the step
  length.

## Reading a render

- **Levels.** Peak below -1 dBFS and no clipped samples. If the output
  limiter engaged, the sound is too hot: lower `program_volume` or the
  oscillator levels.
- **Envelope.** Use `attack_10_90_s`, `decay_to_minus_12db_s`,
  `sustain_level_db_rel_peak` and `release_to_minus_40db_s` as rough guides:

  | Sound | Attack | Sustain | Release |
  | --- | --- | --- | --- |
  | Plucks | under 0.01 s | below -20 dB | — |
  | Pads | above 0.3 s | — | above 1 s |

- **Spectrum.**
  - `centroid_hz`: dark basses sit below 300 Hz, bright leads above
    1.5 kHz.
  - `flatness`: tonal sounds read near 0, noisy ones near 1.
  - `band_energy_percent` shows where the weight is.
  - `strongest_partials` shows the harmonic structure.
- **Pitch.** `pitch.note` and `cents_off` confirm the tuning and the
  oscillator transposition.
- **Onsets.** Use them to check arpeggios, sequences and rhythm.
- **Stereo.** A correlation near 1 is mono.
- **Spectrogram.** Bright horizontal lines are partials. Vertical edges are
  onsets, and a sweeping band is filter movement.
