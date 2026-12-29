# noctum-selkie

Selkie, a synth built on [`noctum-core`](../noctum-core).
One engine makes an excitation, a second one resonates it, and both can be
swapped. `#![no_std]`.
*Layer: instruments. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```text
[ Exciter ] -> [ Resonator ] -> [ Amp ] -> [ Delay ] -> [ Reverb ]
```

Two LFOs, two envelopes, velocity, the mod wheel and aftertouch [modulate](#modulation)
the macros, the pitch and the level. An
[arpeggiator](#arpeggiator) plays the held keys, and a [sequencer](#sequencer) plays
patterns. They share one [clock](#clock) with the LFOs and the delay, and the [delay and reverb](#effects) are off until a
patch turns them up.

[`noctum-desktop-selkie`](../noctum-desktop-selkie) is its desktop app, and
[`selkie-micro`](../hardware/daisy/firmware/README.md#selkie) its firmware for
the Daisy.
`noctum-tools`' `selkie_render` writes WAV demos.

| File | Contents |
| --- | --- |
| [`engine.rs`](src/engine.rs) | `Synth`: `ControlMessage`s and notes in, audio out, around the shared `NotePlayer` (the last key plays; it strikes, or with Legato moves the pitch) |
| [`engine/pattern.rs`](src/engine/pattern.rs), [`pattern_target.rs`](src/pattern_target.rs) | The [sequencer](#sequencer) on that voice, and the parameters that its patterns can move |
| [`param.rs`](src/param.rs), [`global_param.rs`](src/global_param.rs) | `ParamId` and `PARAMS`, the parameters of a patch; `GlobalParam` and `GLOBAL_PARAMS`, those of the instrument |
| [`midi.rs`](src/midi.rs) | What MIDI messages mean to it, for every host: [the table](../noctum-desktop-selkie/README.md#midi) |
| [`patch.rs`](src/patch.rs) | `Patch`, and `PatchFile`, its versioned file form (feature `serde`) |
| [`program.rs`](src/program.rs) | `Program`, a patch with its patterns |
| [`models.rs`](src/models.rs) | The [settings](#settings-of-each-engine) that only one engine has, and which engine has which |
| [`factory.rs`](src/factory.rs) | `FACTORY_PATCHES`, the [sounds that come with it](#factory-patches) |
| [`macros.rs`](src/macros.rs) | What the 0 to 1 of a knob means in hertz and seconds, and its smoothing |
| [`voice/`](src/voice) | The scalar voice: exciter and resonator sections, engine changes, modulation, silence detection |
| [`effects.rs`](src/effects.rs) | The delay and the reverb after the voice, their memory and their tails |

The engines are in `noctum_core::dsp::exciter` (saw, noise, mallet, FM,
wavetable, additive) and
`noctum_core::dsp::resonator` (string, modal, filter, comb, tube). They take hertz and seconds and
sound alike at every sample rate.

## Exciters

A patch and a parameter value hold an engine by its name and its place, so a new
one goes at the end of the list.

| | Colour | Shape | Contour |
| --- | --- | --- | --- |
| Saw | Lowpass, then treble boost | Saw to triangle | Burst to bow |
| Noise | Lowpass, then treble boost | Dust to white noise | Burst to breath |
| Mallet | Hardness: a blow from most of a period to 0.12 ms | Rough head that crackles to smooth | One blow, more and more bounces, then from halfway a roll while the key is held |
| FM | Modulation index 0 to 8, and the lowpass | Ratio 1.41, 3.5, 3, 2, 1 | Burst to held tone |
| Wavetable | Lowpass, then treble boost | Through eight waves: glass, "ee", "ah", narrow pulse, organ, near sine, square, saw (or another bank) | Burst to held tone |
| Additive | The same response, partial by partial | Stretched partials (a bell's) to harmonic ones | Burst to held tone |

The **mallet** is a mass on a Hertzian contact of exponent 5/2 with the loss of
Hunt and Crossley, integrated as it strikes: a slower blow is longer and duller
by itself, so velocity needs no filter. It shapes its own blows; the other
exciters share one envelope. Against a string, a blow lasts at least 6% of a
period, as a bass mallet is heavy and soft.

**FM** is two sine operators after Chowning. Its index is held down where the
partials would pass 20 kHz (less at 44.1 kHz), so high notes and high ratios are
duller instead of aliased: the power that folds back stays 48 dB under the wave
at every rate, against 0 dB without the limit (`noctum-core`'s
`little_of_the_wave_folds_back` measures it). Velocity moves the lowpass rather
than the index, whose partials rise and fall as it grows.

The **wavetable** reads our own spectra, which `noctum-core`'s build script turns
into tables: three [banks](#settings-of-each-engine) of eight waves, each in nine mip levels of half the harmonics of the
one before, from 256. The level that plays has nothing above half the sample
rate, and a new level fades in over a control period. All partials start at
phase 0, so a table holds half a period: 29 kB of 16-bit samples a bank, read as
a Catmull-Rom spline. What is at no harmonic stays 50 dB under the wave
(`little_of_the_waves_folds_back`).

The **additive** exciter adds 28 sines, recursive oscillators after Gordon and
Smith, weighed as a saw through the other exciters' tone. Below Shape 1 they
stretch apart as on a stiff string, up to `B` = 0.02. Partials fade out before
20 kHz (less at 44.1 kHz), so nothing folds back (`nothing_folds_back`, under
-70 dB). 28 is what the Daisy affords: a low note is duller than a saw's, with
nothing above 1.1 kHz at 41 Hz. A new frequency comes at once, a new level in
steps of 8 samples.

## Resonators

As with exciters, a new one goes at the end of the list. Dry passes the exciter
through.

| | Structure | Brightness | Damping |
| --- | --- | --- | --- |
| String | Flexible to stiff | How long the high partials ring | Ring, 12 s to 0.05 s |
| Modal | String, bar, drum skin, plate | How strong and how long the high modes are | Ring |
| Filter | Second resonance from the octave to the 20th harmonic, 14 kHz at most | Level of the second filter, how long it rings, and its slope from 24 to 12 dB per octave | Ring of the first resonance; the second goes from a whistle to a plain lowpass |
| Comb | Second comb: unison, a slow beat, minor third, fifth, octave | As the string's | Ring of both |
| Tube | Bore: widening, straight, narrowing | As the string's | Ring; when blown, from a steady tone to mere breath |

The **filter** is two of `noctum-core`'s OTA four-pole lowpasses side by side. The
first is tuned to ring at the note, for a time in seconds: the resonance and the
corner are computed from where the poles must be, which keeps it in tune at every
rate and ring. What the exciter has below a resonance passes too, so it keeps
more of the exciter than the other resonators do. How far a burst of noise moves one
narrow resonance is up to chance, by 20 dB and more, so a pluck with noise also
knocks: a short thud, the same each time. The second resonance rings for 3 to 90%
of the time that the first does, by Brightness: a strike leaves nothing to hear of
one that ends at once, however loud it is.

The **comb** is two feedback delays side by side, each with a lowpass and half of
the delay memory of the resonator. It has no strike position and no stiffness. A note
below 14.4 Hz is too long for half of the memory: its delay is half a period and
turns the wave upside down, which is in tune but has odd partials only.

The **tube** is a wind instrument's bore as a waveguide after Smith: two
cylinders as long as each other, open at the far end, with one scattering
junction where they meet. The ratio of their cross-sections decides the partials:
1, 2, 4, 5, 7, 8 where it widens three times, 1, 3, 5, 7 where it is straight, 1,
5, 7, 11 where it narrows three times. In between only the note is in tune and
the other partials are not harmonic. The note stays put as Structure moves.

At its closed end is a reed, after McIntyre, Schumacher and Woodhouse, with the
flow through it up to the third order (Worman; Kergomard): it gives back more
than the bore loses for a small wave and less for a large one. A held noise is
its breath, so the tube sounds by itself until the key is released. It hears the
bore through a narrow bandpass at the note, so that it blows no other partial, and
gives at most 25 times the loss of a round. With a high Damping it no longer makes up for
the loss and only breath is left. Every other exciter has a pitch of its own, with
which the reed would beat: with those there is no reed, and the tube only rings.
It has no strike position.

Interpolation would damp a high note twice per round, so above about 2 kHz at
44.1 and 48 kHz (4 kHz at 96 kHz; lower with a dull Brightness) the bore is one
cylinder: straight, or with every partial where it would widen. There the upper
partials ring as long as the note, so the breath and what the reed makes of the
third partial could drown it, by chance from strike to strike. So less breath
enters, and the reed closes by the size of the wave more than by its shape, which
makes few partials. In a scan of 127,000 strikes over the macros, notes 40 to 127
and two velocities, another partial was more than 10 dB over the note after a
second in 16, for a moment. Most were soft notes that were still building up.

## Settings of each engine

Beside the macros, which every engine has, each engine has up to two settings of
its own. A patch keeps those of all engines, and only those of the chosen ones do
anything. At their defaults each engine sounds as it did before there were
settings, bit for bit. The keys start with the engine: `saw_scrape`, `comb_tuning`.

| Engine | Setting | Default | From one end to the other |
| --- | --- | --- | --- |
| Saw | Scrape | 0 | Bow noise on the wave: what the resonator asks for, to the most |
| | Width | 0 | A second copy of the wave turned over: none, a square at 0.25, a pulse of 6% of the period at 1 |
| Noise | Density | 1 | Grains thinned out 256 times, to those of Shape. A strike always has one |
| Mallet | Weight | 0 | Light (a quarter of the contact time, quick bounces) to heavy (four times) |
| FM | Fine | 0 | The modulator a semitone down to one up, by the cube: 0.35 is 4 cents |
| | Feedback | 0 | The modulator from a sine towards a saw |
| Wavetable | Bank | Mixed | Mixed; Sweep, a resonance that climbs over the harmonics; Sparse, wide gaps between harmonics |
| | Detune | 0 | A second copy, up to 30 cents apart, by the square |
| Additive | Partials | 1 | 1 to 28, by the cube |
| | Odd/Even | 0 | Only the odd partials, all, the first and the even ones |
| String, Modal | Strike | 0 | The middle, the place that goes with Colour, the end |
| | Pickup | 0 | The bridge, the end (from 0.25), the middle |
| Filter | Mode | Low | What passes beside the resonances: Low, Band, High |
| | Drive | 0 | Saturation after the filters, up to 18 dB |
| Comb | Polarity | Positive | Every partial, or Negative: odd ones only, at the same pitch |
| | Tuning | 0 | The second comb an octave down to one up from the interval of Structure, by the cube |
| Tube | Breath | 0 | Air in the tone: an eighth, to three times the usual |
| | Reed | 0 | Soft and reedy to stiff and nearly a sine |

They are smoothed over 20 ms, a choice of Filter Mode or Bank fades over 10 ms (over
20 with Detune up: one copy of the wave after the other, which costs less at a time),
and Comb Polarity between two lengths of its delays. No route of the modulation
reaches them.

- **Aliasing.** The second edge of the saw is band-limited as the first is. FM
  Feedback (Tomisawa's, with the mean of two samples) takes from the room that the
  index has, so what folds back stays at -48 dB. Drive uses first-order antiderivative
  antialiasing, after Parker, Zavalishin and Le Bivic, and goes down for notes
  above a few kHz. What folds back of a sine is 40 dB under it. Of the brightest
  waves, high notes at full Drive, Colour, Structure and Brightness, it is 32 dB under
  the whole, most of it above 20 kHz (`the_drive_folds_little_of_a_bright_wave_back`);
  without Drive such a sound has 47 dB.
- **Tuning.** No setting moves the note of a resonator: struck, all stay within a
  cent over 7 notes and 3 sample rates. A blown tube stays within 6 cents with
  every reed, and within 8 as measured with the most breath, whose noise blurs it.
- **Reed and Breath** are heard when Noise blows the tube, with Contour above
  about 0.5. With a wave, held as long, Breath is a hiss on it, over the same range;
  with the mallet it does nothing.
- **Pickup on the modal resonator** is part of what goes into each mode, so a mode
  that rings keeps its level when the pickup moves.
- **Loudness.** A setting over its range moves the loudness by less than 10 dB,
  and by less than 15 dB with noise, whose few grains hit a resonance by chance
  (`tests/models.rs`). The mallet's weight and most of its loudness go apart; two
  detuned waves miss a resonance that rings for long.

## Modulation

Eight routes, each a source, a destination and an amount from -1 to 1.

| Source | Range |
| --- | --- |
| LFO | Triangle and Random from -1 to 1; Saw, Reverse Saw and Square from 0 to 1. 0.05 to 30 Hz, or a length [at the tempo](#clock); with Retrigger every strike starts it anew |
| Envelope | 0 to 1: an ADSR of its own, times from 1 ms to 10 s, started by every strike (not by a legato key) |
| LFO 2, Envelope 2 | A second of each, with settings of its own (`lfo2_`, `env2_`). They run only while a route takes them |
| Velocity | 0 to 1, of the key |
| Mod Wheel | 0 to 1, CC 1 |
| Aftertouch | 0 to 1. Polyphonic aftertouch counts as the channel's, which all voices take |

| Destination | What an amount does |
| --- | --- |
| Colour, Shape, Contour, Structure, Brightness, Damping | Adds `amount x source` to the knob, within 0 to 1. Routes add up |
| Pitch | `24 x amount³` semitones for a full source: 0.2 is a vibrato of 0.2, 0.35 about a semitone, 0.79 an octave. No further than the pitch wheel takes the lowest and highest MIDI note |
| Level | A depth below Resonator Level. Above 0 the source opens the level from `1 - amount` to all of it (an envelope swell, a wheel for volume); below 0 it takes it down. A triangle or random LFO swings over the whole depth. Two routes multiply |

The modulation is added to the macros *after* their 5 ms smoothing, not to the
patch, so a fast LFO or envelope is not dulled. It runs once per control period
(32 samples: 1.5 kHz at 48 kHz); the engines ramp their coefficients in between,
and the level is smoothed per sample. A change of a route or of the envelope
takes 5 ms, so that it does not click. Without a route from them the wheel and
aftertouch change nothing, so patches from before sound the same, bit for bit.

There is one source per route: the wheel cannot scale the depth of an LFO.

## Clock

One clock for all that has a rhythm, as on the Rev2: `bpm`, 30 to 250, and
`clock_divide`, the length of a step (an eighth by default, any of the Rev2's 13
divisions).

| Follows it | How |
| --- | --- |
| Arpeggiator | A step each |
| Sequencer | Its steps have note values of their own, whatever the step is |
| LFO, with `lfo_clock_sync` on | A cycle lasts `lfo_sync_division`: one of the Rev2's 16 lengths from 32 steps to a sixteenth of a step. With steps of an eighth, 8 Steps is a bar. Swing leaves its speed alone |
| Delay, with `delay_sync` not Off | A note value at the tempo, whatever the step is |

LFO sync is off by default, and `lfo_rate` counts then. A synced LFO starts with
every strike if Retrigger is on, so with the arpeggiator on, one cycle spans
several notes only with Retrigger off. Then it also runs on while nothing sounds
and keeps its place in the beat between notes. It is not aligned to where the beat
of a MIDI clock is, only to its tempo.

With the global parameter `MidiClockMode` in a slave mode, the tempo is learnt
from the MIDI clock that the host passes on, for all of them. The arpeggiator and the
sequencer count its ticks, so they wait while none come; the LFO and the delay go on at the last
tempo. MIDI Start, Stop and Continue run the sequencer, except in the mode without them.
Ticks that come while no key is down do not pile up into steps.

## Arpeggiator

The arpeggiator is `noctum_core::arp`, the Rev2's: Up, Down, Up-Down, Assign (the
order of the keys) and Random over one to three octaves, each note once to three
times, one for each step of the [clock](#clock). A step releases the last note and strikes the next, with the
velocity of its key; there is no gate length. The first key starts it at once.
Steps fall on the start of a control period of 32 samples, so up to 0.7 ms early at
48 kHz: within one, each would cost another set of coefficients.

- **Hold** plays on after the keys are up, and so does the sustain pedal while it
  is down.
- **Relatch** makes a new chord replace the notes that Hold or the pedal keeps:
  the first key pressed after all others are up starts the arpeggio anew.
  Without either it does nothing. (The Rev2's replaces held keys instead, and
  does nothing with Hold on.)
- Turned on while keys are down, it takes them over; turned off, it gives them
  back.

## Voices

A build has `VOICES` voices: 16 on a desktop, in blocks of four, and one on the Daisy,
where the four settings below do nothing and its panel does not show them.

| Setting | |
| --- | --- |
| `play_mode` | Mono: the last key, or the one that glides to it. Poly: a voice for each key, the oldest one stolen when all are held. In Poly a glide with Legato on does nothing |
| `unison_voices` | 1 to 16 voices on each note. In Poly, 16 voices play 8 notes of 2 or 4 of 4 |
| `unison_detune` | The outermost voices of a stack, 0 to 50 cents |
| `voice_spread` | How far the voices are apart, left and right. In Poly they take turns; in Mono those of a stack do, and a single voice stays in the middle |

A change of `play_mode` or `unison_voices` releases what sounds and plays the held keys
again. A key is as loud in Poly as in Mono. The voices are summed by one over the root of
the stack's size, so that a stack is about as loud as one voice. A sum near full scale is rounded off.
The spread is added after the effects, which take the middle of the voices.

## Timbres

The engine plays 1, 2 or 4 sounds at once ([`Synth::set_timbre_count`]), each on an
equal share of the 16 voices, which are whole blocks of four. A timbre has its own patch,
patterns, arpeggiator, delay and reverb, and a [`Zone`]: a key range, a MIDI channel or all
of them, a level, a pan and a transpose. Stack, split and a channel each are zones. Tempo,
MIDI clock, pitch bend, modulation wheel, pressure and the pedal are shared.

A new count fades the sound out, then every note and pattern stops. The layer of a
`ControlMessage` is a timbre; the calls without a number of a timbre reach the edited one.
The Daisy has one voice and so one timbre.

A patch file holds them as a [`Multi`]: the first timbre as before, then `zone` and
`timbres`, each with its sound, patterns and zone, at `schema_version` 3. One timbre that
is played everywhere is written as before, so old files and new ones of that kind are the
same. An older build refuses a version 3 file. The Daisy's records hold one sound.

## Sequencer

The patterns are `noctum_core::sequencer`'s, the Rev2's: rows of notes, a gate row for
the held keys, and rows that move a parameter. In Poly each row of notes has voices of
its own. In Mono the last note that starts sounds, and after it a held key sounds again.

- **Patterns are apart from the patch.** `Synth::set_patterns` hands over a
  `PatternBank`, `apply_patch` leaves it alone, and `take_used_patterns` gives the old
  ones back, so the audio thread frees nothing.
- **What a row can move**: the ten knobs, the rates of the two LFOs, the amounts of the eight
  routes and the mixes of the delay and the reverb (`PATTERN_TARGETS`), besides the
  pattern's own glide. A row holds its target by the number of the parameter. A step at
  100% with the row at 100% moves it by its whole range; rows on the same one add up.
- **It lies over the patch**: `Synth::patch` does not change, and when the
  pattern stops the sound is the patch's again.
- **With the arpeggiator on**, a pattern that runs free makes it wait and has the keys
  sound as they are. With a pattern that keys run, the arpeggiator keeps the keys, and
  its notes step a pattern that plays a step for each key. One that a key starts and
  that only has parameter rows, as those of the factory's arpeggios, runs while the
  arpeggiator plays.
- Steps fall on the start of a control period, as the arpeggiator's do.

In a patch file the patterns are under `patterns`, only if there are any. Such a file
has version 2, which earlier builds refuse; all others stay at version 1.

## Effects

The delay comes first, then the reverb, both in `noctum_core::dsp::effects`. Each
has a mix from 0 to 1, which is 0 in a new patch: then it does not run, and the
output is that of the voice, bit for bit, as before there were effects. An effect
adds to what goes into it and takes nothing away.

| | |
| --- | --- |
| Delay time | 20 ms to 2 s by equal ratios, or with Sync one of the Rev2's eleven note values at the tempo, halved until it fits. A change crossfades in 35 ms |
| Delay feedback | Up to 0.9, through a soft clip |
| Delay tone | A lowpass in the loop, 500 Hz to 16 kHz: each repeat is darker. The delay is mono |
| Reverb decay | 0.3 to 10 s to fall by 60 dB; the feedback delay network of eight lines, stereo |
| Reverb tone | A lowpass in the tail, 1 to 12 kHz |

Echoes and reverberation go on after the notes end, and `is_sounding` counts
them. Once all is under -100 dB for longer than the delay time, the memory is
forgotten and the output is exactly silent. Turning a mix to 0 fades that effect
out, and one turned on again starts empty. With the reverb on, the two channels
differ; `process_interleaved` with one channel gives their mean. The sum of voice
and effects is rounded off near full scale, so the output stays within ±1.

## Threads

The engine implements `noctum_core::jobs::PhasedEngine`, so a host with threads
can give the voices to a pool
([`noctum-parallel`](../noctum-parallel)'s `ParallelEngine`); the desktop app and
the Noctum Mini do. Each sounding voice is a chain of its own and shares nothing
with the others. Their outputs are summed in voice order on the calling thread,
which also runs the effects, so the output is the same, bit for bit, on any
number of threads (`tests/parallel.rs`).

## Memory

Nothing allocates. The host gives the engine one buffer,
`delay_memory_len(sample_rate)` samples: at 48 kHz, 53 kB for each voice and 461 kB
for the effects.

| Part | Holds | At 48 kHz |
| --- | --- | --- |
| Each voice | Two resonators tuned to the lowest MIDI note with the pitch wheel down | 53 kB |
| Delay | 2 s | 384 kB |
| Reverb | 0.4 s for the lines of the network | 77 kB |

On the Daisy it is in SDRAM. Having the voice's part in DTCM was measured there
and gains nothing: 3% at most, and nothing in the slowest blocks. The effects keep their part whether they are on or
off, and none of it is cleared on the audio thread. The engine itself takes about 10 kB for each voice and a few more.

## Cost on the Daisy

The most the engine takes is 6,906 cycles a sample of the 10,000 there are: both
engines changing, all knobs moving, both effects on and every
[setting](#settings-of-each-engine) at its dearest. What the settings that cost
something add to a voice whose macros move, in its slowest block:

| | Adds, cycles per sample |
| --- | --- |
| String Pickup | 359 |
| Saw Width | 227 |
| Wavetable Detune | 181 |
| Filter Drive | 179 |
| Filter Mode, other than Low | 120 |
| The others | under 50 each |

`bench-selkie` has cases for all of it: each
pair with every setting at its end, and the choices changing with the engines
(`memory=sdram+fx+settings`), and each setting by itself (`case=setting-…`).

The parts of the engine take turns at up to 32 samples each: exciter, resonator,
delay, reverb. A run ends where something changes, so the result is that of one
sample after the other, to the last bit, whatever the size of the buffer. In a run
the state of a part stays in registers, and the reverb reads and writes its lines in
pieces.

Cycles per sample at 48 kHz, of 10,000, measured on a Daisy Seed on 2026-12-27
with `make -C hardware/daisy bench-selkie-micro-1`: one voice, delay memory in
SDRAM, blocks of 32 frames. Each figure is the average over 512 blocks, except
where it says slowest block. With the effects off:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Arpeggiated, slowest | Modulated, slowest | Modulated, four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Noise, no resonator | 375 | 492 | 442 | 570 | 487 | 404 | 658 | 3,481 |
| Saw, no resonator | 558 | 673 | 624 | 765 | 675 | 598 | 850 | 3,672 |
| Mallet, no resonator | 361 | 584 | 536 | 657 | 570 | 507 | 758 | 3,511 |
| FM, no resonator | 547 | 657 | 611 | 740 | 655 | 583 | 825 | 3,657 |
| Wavetable, no resonator | 532 | 638 | 707 | 838 | 755 | 567 | 924 | 3,635 |
| Additive, no resonator | 563 | 861 | 739 | 875 | 786 | 781 | 1,032 | 3,667 |
| Noise into string | 817 | 1,235 | 1,249 | 1,386 | 1,242 | 944 | 1,474 | 4,369 |
| Saw into string | 1,000 | 1,423 | 1,440 | 1,580 | 1,420 | 1,141 | 1,666 | 4,567 |
| Mallet into string | 820 | 1,236 | 1,366 | 1,484 | 1,386 | 1,109 | 1,644 | 4,354 |
| FM into string | 988 | 1,403 | 1,418 | 1,557 | 1,399 | 1,118 | 1,641 | 4,545 |
| Wavetable into string | 973 | 1,388 | 1,520 | 1,654 | 1,504 | 1,100 | 1,745 | 4,531 |
| Additive into string | 1,004 | 1,610 | 1,534 | 1,671 | 1,531 | 1,324 | 1,788 | 4,556 |
| Noise into modal | 1,157 | 2,880 | 2,799 | 2,484 | 2,393 | 2,814 | 3,063 | 4,539 |
| Saw into modal | 1,330 | 3,023 | 2,964 | 2,661 | 2,571 | 2,956 | 3,193 | 4,733 |
| Mallet into modal | 1,161 | 2,982 | 2,914 | 2,628 | 2,542 | 2,909 | 3,182 | 4,567 |
| FM into modal | 1,319 | 3,005 | 2,953 | 2,636 | 2,553 | 2,932 | 3,183 | 4,714 |
| Wavetable into modal | 1,304 | 3,023 | 3,058 | 2,734 | 2,650 | 2,916 | 3,273 | 4,697 |
| Additive into modal | 1,335 | 3,240 | 3,086 | 2,772 | 2,681 | 3,137 | 3,385 | 4,724 |
| Noise into filter | 718 | 928 | 887 | 1,023 | 934 | 858 | 1,147 | 3,900 |
| Saw into filter | 876 | 1,093 | 1,044 | 1,184 | 1,093 | 1,018 | 1,274 | 4,091 |
| Mallet into filter | 706 | 1,014 | 1,002 | 1,140 | 1,040 | 939 | 1,234 | 3,931 |
| FM into filter | 864 | 1,097 | 1,028 | 1,165 | 1,077 | 1,002 | 1,247 | 4,074 |
| Wavetable into filter | 850 | 1,060 | 1,125 | 1,263 | 1,177 | 986 | 1,346 | 4,055 |
| Additive into filter | 881 | 1,310 | 1,186 | 1,294 | 1,206 | 1,202 | 1,453 | 4,086 |
| Noise into comb | 895 | 1,302 | 1,508 | 1,646 | 1,440 | 1,077 | 1,733 | 4,497 |
| Saw into comb | 1,077 | 1,486 | 1,701 | 1,840 | 1,616 | 1,268 | 1,924 | 4,690 |
| Mallet into comb | 891 | 1,494 | 1,615 | 1,733 | 1,567 | 1,280 | 1,942 | 4,526 |
| FM into comb | 1,065 | 1,468 | 1,679 | 1,816 | 1,594 | 1,248 | 1,903 | 4,665 |
| Wavetable into comb | 1,050 | 1,455 | 1,778 | 1,917 | 1,709 | 1,235 | 2,004 | 4,648 |
| Additive into comb | 1,080 | 1,671 | 1,795 | 1,929 | 1,729 | 1,453 | 2,030 | 4,675 |
| Noise into tube | 950 | 1,452 | 1,522 | 1,659 | 1,452 | 1,125 | 1,742 | 4,540 |
| Saw into tube | 1,002 | 1,509 | 1,576 | 1,728 | 1,505 | 1,188 | 1,806 | 4,730 |
| Mallet into tube | 818 | 1,475 | 1,471 | 1,607 | 1,456 | 1,162 | 1,768 | 4,572 |
| FM into tube | 990 | 1,492 | 1,558 | 1,700 | 1,493 | 1,166 | 1,781 | 4,715 |
| Wavetable into tube | 976 | 1,477 | 1,666 | 1,804 | 1,591 | 1,151 | 1,881 | 4,695 |
| Additive into tube | 1,006 | 1,698 | 1,675 | 1,815 | 1,619 | 1,372 | 1,879 | 4,716 |

With the delay and the reverb on, both mixes at half:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Arpeggiated, slowest | Modulated, slowest | Modulated, four notes every block, slowest | Both engines changing, slowest | Effect knobs moving too, slowest |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Noise, no resonator | 1,482 | 1,630 | 1,830 | 1,724 | 1,606 | 1,545 | 1,798 | 4,579 | 5,040 |
| Saw, no resonator | 1,666 | 1,816 | 1,998 | 1,917 | 1,811 | 1,736 | 1,993 | 4,767 | 5,245 |
| Mallet, no resonator | 1,467 | 1,715 | 1,910 | 1,787 | 1,706 | 1,610 | 1,906 | 4,614 | 5,030 |
| FM, no resonator | 1,654 | 1,811 | 1,994 | 1,891 | 1,795 | 1,715 | 1,971 | 4,753 | 5,231 |
| Wavetable, no resonator | 1,639 | 1,788 | 2,093 | 1,990 | 1,900 | 1,694 | 2,067 | 4,727 | 5,200 |
| Additive, no resonator | 1,670 | 2,011 | 2,119 | 2,019 | 1,931 | 1,923 | 2,172 | 4,781 | 5,223 |
| Noise into string | 1,918 | 2,348 | 2,639 | 2,537 | 2,390 | 2,088 | 2,607 | 5,467 | 5,934 |
| Saw into string | 2,099 | 2,529 | 2,780 | 2,732 | 2,566 | 2,272 | 2,800 | 5,663 | 6,131 |
| Mallet into string | 1,919 | 2,358 | 2,741 | 2,629 | 2,512 | 2,205 | 2,753 | 5,448 | 5,933 |
| FM into string | 2,088 | 2,517 | 2,779 | 2,703 | 2,549 | 2,257 | 2,770 | 5,639 | 6,108 |
| Wavetable into string | 2,073 | 2,508 | 2,882 | 2,788 | 2,643 | 2,255 | 2,870 | 5,627 | 6,101 |
| Additive into string | 2,104 | 2,743 | 2,914 | 2,793 | 2,678 | 2,460 | 2,939 | 5,676 | 6,121 |
| Noise into modal | 2,265 | 4,069 | 4,184 | 3,618 | 3,516 | 3,924 | 4,137 | 5,639 | 6,110 |
| Saw into modal | 2,442 | 4,160 | 4,343 | 3,788 | 3,686 | 4,068 | 4,308 | 5,828 | 6,306 |
| Mallet into modal | 2,267 | 4,079 | 4,327 | 3,839 | 3,738 | 4,053 | 4,362 | 5,693 | 6,107 |
| FM into modal | 2,426 | 4,150 | 4,341 | 3,773 | 3,694 | 4,054 | 4,305 | 5,825 | 6,275 |
| Wavetable into modal | 2,412 | 4,139 | 4,447 | 3,858 | 3,776 | 4,053 | 4,384 | 5,802 | 6,262 |
| Additive into modal | 2,442 | 4,362 | 4,467 | 3,910 | 3,819 | 4,266 | 4,485 | 5,819 | 6,315 |
| Noise into filter | 1,825 | 2,073 | 2,263 | 2,167 | 2,058 | 2,000 | 2,314 | 5,005 | 5,469 |
| Saw into filter | 1,988 | 2,260 | 2,415 | 2,324 | 2,213 | 2,159 | 2,403 | 5,189 | 5,663 |
| Mallet into filter | 1,809 | 2,141 | 2,407 | 2,347 | 2,205 | 2,050 | 2,427 | 5,033 | 5,463 |
| FM into filter | 1,972 | 2,255 | 2,421 | 2,328 | 2,200 | 2,153 | 2,384 | 5,172 | 5,665 |
| Wavetable into filter | 1,957 | 2,202 | 2,511 | 2,402 | 2,310 | 2,118 | 2,491 | 5,151 | 5,643 |
| Additive into filter | 1,988 | 2,458 | 2,524 | 2,444 | 2,343 | 2,340 | 2,597 | 5,187 | 5,647 |
| Noise into comb | 2,006 | 2,442 | 2,887 | 2,795 | 2,583 | 2,216 | 2,865 | 5,587 | 6,061 |
| Saw into comb | 2,188 | 2,626 | 3,044 | 2,994 | 2,748 | 2,392 | 3,058 | 5,781 | 6,263 |
| Mallet into comb | 2,003 | 2,580 | 2,966 | 2,874 | 2,702 | 2,352 | 3,043 | 5,622 | 6,070 |
| FM into comb | 2,176 | 2,617 | 3,035 | 2,970 | 2,741 | 2,383 | 3,034 | 5,762 | 6,244 |
| Wavetable into comb | 2,162 | 2,599 | 3,146 | 3,040 | 2,831 | 2,375 | 3,137 | 5,747 | 6,232 |
| Additive into comb | 2,192 | 2,825 | 3,186 | 3,062 | 2,896 | 2,586 | 3,230 | 5,783 | 6,246 |
| Noise into tube | 2,061 | 2,587 | 2,824 | 2,802 | 2,594 | 2,267 | 2,868 | 5,621 | 6,117 |
| Saw into tube | 2,113 | 2,631 | 2,867 | 2,842 | 2,631 | 2,326 | 2,922 | 5,823 | 6,309 |
| Mallet into tube | 1,928 | 2,573 | 2,809 | 2,733 | 2,633 | 2,262 | 2,878 | 5,662 | 6,100 |
| FM into tube | 2,101 | 2,631 | 2,855 | 2,817 | 2,623 | 2,312 | 2,899 | 5,799 | 6,285 |
| Wavetable into tube | 2,087 | 2,608 | 2,951 | 2,926 | 2,726 | 2,292 | 2,996 | 5,795 | 6,279 |
| Additive into tube | 2,117 | 2,841 | 2,968 | 2,944 | 2,779 | 2,516 | 2,979 | 5,827 | 6,287 |

A change is to every pair with another exciter and another resonator, with the macros
still, moving and modulated. Modulated is a route to every destination: a fast
LFO to the six macros and the pitch, the envelope to the level. Arpeggiated is
four keys over three octaves at 250 BPM and the shortest step. The last column
moves the macros together with the delay time and tone and the reverb decay and
tone, also while both engines change, which is the worst of the tables, with the settings
at their defaults: 6,315, or 6,402 with the arpeggiator on (`change_arp_max`, not in the
tables). Without the effects' knobs the worst is 5,828. A held note
with effects costs about 1,100 more than without: 284 for the delay and 869 for
the reverb, each measured by itself. The figures leave out USB, MIDI and the
screen.

Notes that start or end between two samples cost the coefficients of one: the
voice computes them when it renders the next sample.

A modal resonator costs more than twice as much while its macros move, by a knob or by the
modulation, since every mode's coefficients are computed again each 32 samples.
An LFO moves them for as long as a note sounds, so this is what such a patch
costs, not a passing peak. While Structure and Strike stand still it keeps
the ratios of its modes, their logarithms and how far a strike moves them.

With no resonator a modulated engine stays within 230 cycles of the held one.

### Budget for new engines

At most 8,000 cycles for the audio of a block, so that the rest is left for USB,
MIDI and the screen: 1,700 of them for effects, 6,300 for the voice.
The voice is at its most expensive while both engines change, when two exciters
and two resonators run. So the limits are such that two of each fit, with the modal
resonator as one of the two resonators:

| Per engine, cycles per sample, slowest block | At most | Today |
| --- | --- | --- |
| Exciter: its case with no resonator | 900 | additive, 875; wavetable, 838; saw, 765 |
| Resonator: what it adds to that | 1,300 | tube, 1,089; comb, 1,079; string, 830; filter, 483 |
| Modal resonator alone may add | 3,200 | 2,410 |

`2 x 900 + 3,200 + 1,300 = 6,300`; measured, the voice takes at most
4,809. Two cases are over 900. With a route to every destination, all macros
moving and four notes in every block, the additive exciter takes 1,032 and the wavetable
924. Notes, routes and knobs are some 290 of that, as the noise's row shows.
A second resonator as expensive as the modal one would first need a change of engine to
cost less. The effects take up to 1,409 of their 1,700, and 1,631 while their knobs move.
A resonator must also fit the delay memory there is now. An
engine is in budget when `bench-selkie` says so on the board, not by a desktop
figure.

How the compiler lays out the
voice moves figures of engines that did not change by up to 100 cycles.
So after adding an engine, compare the whole table, not only its rows. Four
things keep the rest near what it was: what a new engine runs stays out of line,
engines are built out of line, the resonator section calls its engines without a
closure (the compiler may put one in slow memory, for 60 cycles a sample), and
the sections and slots of the voice hold their engines last
([`exciter.rs`](src/voice/exciter.rs), [`slots.rs`](src/voice/slots.rs)).

## Loudness

The macros change the sound, not the level: a resonator makes up for how long a burst
is, how long it rings itself, how many modes it has and how far the exciter is
filtered. With a resonator, notes 24 to 96 with one macro at a time across its range
stay within 23 dB for each pair of engines, struck or held, and within 25 dB for
all of them together (loudest 100 ms, K-weighted). Most of that is what a short,
dull or very low note loses by nature. A damper only takes away: the exciter does
not make up for the shorter ring of a released note. Check it after a change of
an engine or a macro law:

```bash
cargo run --release -p noctum-tools --bin selkie_loudness -- --max-spread 25
```

## Factory patches

`FACTORY_PATCHES` are 64 patches in the folders Arp, Bass, FX, Keys, Lead, Mallet,
Pad, Pluck and Wind. Between them they use every exciter, every resonator and every
setting of each, and 35 of the 36 pairs: the mallet with no resonator is too quiet to
stand beside the others. They are
constants of the crate, so a host needs neither files nor `serde` to have them;
the desktop app writes them into its library's `Factory` folder.
A name starts with a number and the folder, as in `008-BASS-Round Bass`, and the array
is in that order, which is what a MIDI program change counts. 001 to 039 go folder
by folder and skip the numbers of patches that were dropped; 040 to 070 go folder by
folder again.

Each comes with a [`Sequence`](src/factory/sequence.rs): notes, in Poly several rows
of them for chords, and rows that move parameters, in steps of their own length and
direction so that they drift against each other.
`FactoryPatch::program` gives the patch with it as a pattern. Most run free: Play
starts them, keys transpose them, and while stopped the keys play the sound. The
arpeggiated ones have rows that run while the arpeggiator plays.

`tests/factory.rs` checks that each one stays finite and under 0.9 of full
scale (held keys too, for 10 s at the keys where pads build up), falls silent
after its keys, that no controller detunes it, that a bass is heard at the
pitch of its key, and that they are within 7 dB of each other
(6.8 dB now: loudest 100 ms, K-weighted, mean of notes 36, 48 and 60, velocity
0.8). After a change of an engine, a macro law or a patch, run it with
`--nocapture` for the levels, and listen:

```bash
cargo run --release -p noctum-tools --bin selkie_render -- --factory
cargo run --release -p noctum-tools --bin selkie_render -- --sequences
```

`tests/factory_sequences.rs` plays every sequence: heard, under 0.9, silent after Stop.

## Frozen format

The parameter list and the patch format of version 1 are frozen as of
2026-12-26. A patch file, a controller map and a host may rely on:

- the number, key, name, range and default of every parameter, and the number
  of every global one;
- the place and the name of every choice, both as a parameter value and as a
  file holds it;
- the fields of a patch file, and `schema_version` 1.

Before anything had been released, two names were changed on the same day: the
resonator was called the body (a file with the old names still loads), and the
key of LFO Retrigger was `lfo_sync`.

What may still change without a new version: a new parameter at the end of
`ParamId`, whose default leaves every older patch sounding as before, and a new
choice at the end of its list. A file from before has neither and gets the
defaults. A file from after loads in an older build as long as it holds no
choice that the build does not know: unknown fields are passed over, an unknown
choice fails the load. Anything else, such as another meaning, range or default
of a parameter, takes a new `schema_version` and code that reads version 1.

A host without files stores a `NamedPatch`: `encode` makes 392 bytes of the name
and every parameter in the order of `ParamId`, and `decode` reads them back by the
same rules. The layout is in [`src/record.rs`](src/record.rs) and is frozen too; the
Daisy firmware keeps its user patches so.

`tests/freeze.rs` holds the list
([`params-v1.txt`](tests/golden/params-v1.txt)) and a patch with no value at its
default ([`patch-v1.selkie`](tests/golden/patch-v1.selkie)). Add to them; do
not change what is there. The sound is not frozen: what a macro means in hertz
and seconds, and the engines, may still be refined.

## Engine changes

A voice has two slots for resonators, each with its own delay memory. When the
engine changes under a held note, the two crossfade in 30 ms. When a note
starts on another engine, that engine is heard in full at once, and the old
resonator fades out alone.

## Playing

| | |
| --- | --- |
| Velocity | Louder over about 20 dB; a soft key is also duller: a lower Colour, or for the mallet a longer contact |
| Glide | Up to 2 seconds from key to key, at an even speed in semitones |
| Legato | Off: every key strikes. On: a key pressed while another is held moves the pitch without a strike, and only then does it glide |
| Damper | How long a released resonator rings: 12 seconds at 0, 0.4 by default, 0.05 at 1 |
| Pitch bend | Two semitones either way |
| Strike position | From near the middle with a low Colour to near the end with a high one, for the string and the modal resonator; [Strike](#settings-of-each-engine) moves it from there |

## Not there yet

The modulation reaches no
setting of the arpeggiator, the effects or of a single engine.

## Tests

The test profile is optimised, as they render a lot of audio.

```bash
RUST_MIN_STACK=16777216 cargo test -p noctum-selkie
make test-selkie-matrix   # every build shape, the Daisy's included; also in CI
cargo build -p noctum-selkie --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite --target thumbv7em-none-eabihf
```
