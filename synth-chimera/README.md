# synth-chimera

Chimera (a working name), a mono synth built on [`synth-core`](../synth-core).
One engine makes an excitation, a second one resonates it, and both can be
swapped. `#![no_std]`.
*Layer: instruments. See the [workspace map](../docs/src/sdk/workspace.md).*

```text
[ Exciter ] -> [ Resonator ] -> [ Amp ] -> [ Delay ] -> [ Reverb ]
```

An LFO, an envelope, velocity, the mod wheel and aftertouch [modulate](#modulation)
the macros, the pitch and the level. An
[arpeggiator](#arpeggiator) plays the held keys. It shares one [clock](#clock)
with the LFO and the delay, and the [delay and reverb](#effects) are off until a
patch turns them up.

[`synth-desktop-chimera`](../synth-desktop-chimera) is its desktop app, and
[`chimera-micro`](../hardware/daisy/firmware/README.md#chimera) its firmware for
the Daisy.
`synth-tools`' `chimera_render` writes WAV demos.

| File | Contents |
| --- | --- |
| [`engine.rs`](src/engine.rs) | `SynthEngine`: `ControlMessage`s and notes in, audio out, around the shared `NotePlayer` (the last key plays; it strikes, or with Legato moves the pitch) |
| [`param.rs`](src/param.rs), [`global_param.rs`](src/global_param.rs) | `ParamId` and `PARAMS`, the parameters of a patch; `GlobalParam` and `GLOBAL_PARAMS`, those of the instrument |
| [`midi.rs`](src/midi.rs) | What MIDI messages mean to it, for every host: [the table](../synth-desktop-chimera/README.md#midi) |
| [`patch.rs`](src/patch.rs) | `Patch`, and `PatchFile`, its versioned file form (feature `serde`) |
| [`models.rs`](src/models.rs) | The [settings](#settings-of-each-engine) that only one engine has, and which engine has which |
| [`factory.rs`](src/factory.rs) | `FACTORY_PATCHES`, the [sounds that come with it](#factory-patches) |
| [`macros.rs`](src/macros.rs) | What the 0 to 1 of a knob means in hertz and seconds, and its smoothing |
| [`voice/`](src/voice) | The scalar voice: exciter and resonator sections, engine changes, modulation, silence detection |
| [`effects.rs`](src/effects.rs) | The delay and the reverb after the voice, their memory and their tails |

The engines are in `synth_core::dsp::exciter` (saw, noise, mallet, FM,
wavetable, additive) and
`synth_core::dsp::resonator` (string, modal, filter, comb, tube). They take hertz and seconds and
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
at every rate, against 0 dB without the limit (`synth-core`'s
`little_of_the_wave_folds_back` measures it). Velocity moves the lowpass rather
than the index, whose partials rise and fall as it grows.

The **wavetable** reads our own spectra, which `synth-core`'s build script turns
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

The **filter** is two of `synth-core`'s OTA four-pole lowpasses side by side. The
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
| Velocity | 0 to 1, of the key |
| Mod Wheel | 0 to 1, CC 1 |
| Aftertouch | 0 to 1. The synth is mono, so polyphonic aftertouch counts as the channel's |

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

There is one source per route: the wheel cannot scale the depth of the LFO.

## Clock

One clock for all that has a rhythm, as on the Rev2: `bpm`, 30 to 250, and
`clock_divide`, the length of a step (an eighth by default, any of the Rev2's 13
divisions).

| Follows it | How |
| --- | --- |
| Arpeggiator | A step each |
| LFO, with `lfo_clock_sync` on | A cycle lasts `lfo_sync_division`: one of the Rev2's 16 lengths from 32 steps to a sixteenth of a step. With steps of an eighth, 8 Steps is a bar. Swing leaves its speed alone |
| Delay, with `delay_sync` not Off | A note value at the tempo, whatever the step is |

LFO sync is off by default, and `lfo_rate` counts then. A synced LFO starts with
every strike if Retrigger is on, so with the arpeggiator on, one cycle spans
several notes only with Retrigger off. Then it also runs on while nothing sounds
and keeps its place in the beat between notes. It is not aligned to where the beat
of a MIDI clock is, only to its tempo.

With the global parameter `MidiClockMode` in a slave mode, the tempo is learnt
from the MIDI clock that the host passes on, for all three. The arpeggiator counts
its ticks, so it waits while none come; the LFO and the delay go on at the last
tempo. MIDI Start, Stop and Continue do nothing: there is no sequencer to start.
Ticks that come while no key is down do not pile up into steps.

## Arpeggiator

The arpeggiator is `synth_core::arp`, the Rev2's: Up, Down, Up-Down, Assign (the
order of the keys) and Random over one to three octaves, each note once to three
times, one for each step of the [clock](#clock). A step releases the last note and strikes the next, with the
velocity of its key; there is no gate length. The first key starts it at once.

- **Hold** plays on after the keys are up, and so does the sustain pedal while it
  is down.
- **Relatch** makes a new chord replace the notes that Hold or the pedal keeps:
  the first key pressed after all others are up starts the arpeggio anew.
  Without either it does nothing. (The Rev2's replaces held keys instead, and
  does nothing with Hold on.)
- Turned on while keys are down, it takes them over; turned off, it gives them
  back.

## Effects

The delay comes first, then the reverb, both in `synth_core::dsp::effects`. Each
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

## Memory

Nothing allocates. The host gives the engine one buffer,
`delay_memory_len(sample_rate)` samples, 514 kB at 48 kHz:

| Part | Holds | At 48 kHz |
| --- | --- | --- |
| Voice | Two resonators tuned to the lowest MIDI note with the pitch wheel down | 53 kB |
| Delay | 2 s | 384 kB |
| Reverb | 0.4 s for the lines of the network | 77 kB |

On the Daisy it is in SDRAM. Having the voice's part in DTCM was measured there
and gains nothing: 3% at most, and nothing in the slowest blocks. The effects keep their part whether they are on or
off, and none of it is cleared on the audio thread. The engine itself takes 12 kB.

## Cost on the Daisy

The figures below are from before the engines had
[settings of their own](#settings-of-each-engine), and have not been measured again.
At their defaults the settings add a few tests per sample, too little to see on a
desktop CPU. What they add when turned up is an **estimate**, from the instructions
of the Daisy's code and the times of its build shape on a desktop CPU:

| | Adds, cycles per sample |
| --- | --- |
| Filter Drive | 200 to 250 |
| Wavetable Detune | 200 to 250, and 500 to 600 in all while a new Bank fades in |
| String Pickup | 150 to 250 |
| Saw Width | 100 to 200 |
| Filter Mode, other than Low | about 100 |
| The others | under 50 each |

So with Detune or Width up, the wavetable and the saw exciter are further over
their share. The worst case there is, engines and effect knobs all moving, would go
from 8,148 to about 8,500, and to 9,200 at the very most: with a pulse that gives way
to a detuned wavetable or the other way round, a new Bank, and a string with its
Pickup up. The firmware's audio task keeps 9,375 free for that and for its
copies ([`PERFORMANCE.md`](../hardware/daisy/firmware/PERFORMANCE.md#chimera-firmware)),
which needs a measurement. `bench-chimera` has cases for all of it: each
pair with every setting at its end, and the choices changing with the engines
(`memory=sdram+fx+settings`), and each setting by itself (`case=setting-…`).

Cycles per sample at 48 kHz, of 10,000, measured on a Daisy Seed on 2026-12-26
with `make -C hardware/daisy bench-chimera-micro-1`: one voice, delay memory in
SDRAM, blocks of 32 frames. Each figure is the average over 512 blocks, except
where it says slowest block. With the effects off:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Arpeggiated, slowest | Modulated, slowest | Modulated, four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Noise, no resonator | 423 | 543 | 476 | 605 | 568 | 451 | 681 | 4,649 |
| Saw, no resonator | 804 | 964 | 893 | 997 | 947 | 884 | 1,119 | 4,986 |
| Mallet, no resonator | 472 | 748 | 685 | 814 | 725 | 666 | 899 | 4,779 |
| FM, no resonator | 645 | 772 | 695 | 828 | 822 | 696 | 915 | 4,888 |
| Wavetable, no resonator | 626 | 742 | 778 | 907 | 864 | 654 | 992 | 4,866 |
| Additive, no resonator | 674 | 947 | 812 | 940 | 918 | 867 | 1,095 | 4,987 |
| Noise into string | 1,011 | 1,378 | 1,384 | 1,517 | 1,373 | 1,093 | 1,601 | 5,528 |
| Saw into string | 1,412 | 1,842 | 1,796 | 1,936 | 1,781 | 1,543 | 2,063 | 5,874 |
| Mallet into string | 1,053 | 1,436 | 1,588 | 1,698 | 1,609 | 1,332 | 1,863 | 5,582 |
| FM into string | 1,253 | 1,629 | 1,626 | 1,756 | 1,621 | 1,338 | 1,841 | 5,772 |
| Wavetable into string | 1,231 | 1,603 | 1,708 | 1,840 | 1,704 | 1,311 | 1,930 | 5,746 |
| Additive into string | 1,273 | 1,800 | 1,720 | 1,855 | 1,723 | 1,509 | 1,960 | 5,871 |
| Noise into modal | 1,608 | 3,745 | 3,731 | 3,852 | 3,788 | 3,673 | 3,903 | 5,815 |
| Saw into modal | 2,000 | 4,172 | 4,145 | 4,270 | 4,187 | 4,093 | 4,327 | 6,155 |
| Mallet into modal | 1,713 | 3,951 | 3,910 | 4,046 | 3,948 | 3,890 | 4,125 | 5,940 |
| FM into modal | 1,874 | 3,963 | 3,971 | 4,103 | 4,011 | 3,884 | 4,125 | 6,055 |
| Wavetable into modal | 1,863 | 3,987 | 4,061 | 4,194 | 4,118 | 3,872 | 4,208 | 6,032 |
| Additive into modal | 1,879 | 4,183 | 4,087 | 4,218 | 4,127 | 4,074 | 4,304 | 6,146 |
| Noise into filter | 828 | 1,049 | 984 | 1,114 | 1,168 | 968 | 1,245 | 5,127 |
| Saw into filter | 1,235 | 1,546 | 1,479 | 1,546 | 1,544 | 1,469 | 1,709 | 5,467 |
| Mallet into filter | 916 | 1,247 | 1,221 | 1,355 | 1,295 | 1,163 | 1,441 | 5,253 |
| FM into filter | 1,068 | 1,315 | 1,234 | 1,363 | 1,383 | 1,212 | 1,439 | 5,352 |
| Wavetable into filter | 1,056 | 1,269 | 1,329 | 1,456 | 1,381 | 1,194 | 1,539 | 5,336 |
| Additive into filter | 1,072 | 1,501 | 1,366 | 1,469 | 1,487 | 1,395 | 1,624 | 5,457 |
| Noise into comb | 1,103 | 1,497 | 1,694 | 1,822 | 1,604 | 1,265 | 1,906 | 5,775 |
| Saw into comb | 1,571 | 2,000 | 2,150 | 2,282 | 2,069 | 1,767 | 2,414 | 6,104 |
| Mallet into comb | 1,163 | 1,796 | 1,901 | 2,019 | 1,868 | 1,551 | 2,205 | 5,897 |
| FM into comb | 1,363 | 1,758 | 1,940 | 2,072 | 1,875 | 1,527 | 2,159 | 6,007 |
| Wavetable into comb | 1,355 | 1,735 | 2,059 | 2,191 | 1,981 | 1,502 | 2,279 | 5,989 |
| Additive into comb | 1,365 | 1,920 | 2,026 | 2,157 | 1,957 | 1,681 | 2,250 | 6,102 |
| Noise into tube | 1,174 | 1,668 | 1,738 | 1,872 | 1,657 | 1,320 | 1,962 | 5,810 |
| Saw into tube | 1,514 | 2,012 | 2,047 | 2,183 | 1,959 | 1,692 | 2,317 | 6,142 |
| Mallet into tube | 1,133 | 1,810 | 1,800 | 1,901 | 1,777 | 1,484 | 2,106 | 5,933 |
| FM into tube | 1,356 | 1,810 | 1,883 | 2,010 | 1,796 | 1,480 | 2,101 | 6,048 |
| Wavetable into tube | 1,334 | 1,785 | 1,965 | 2,094 | 1,879 | 1,455 | 2,188 | 6,029 |
| Additive into tube | 1,376 | 1,958 | 1,950 | 2,081 | 1,899 | 1,654 | 2,173 | 6,143 |

With the delay and the reverb on, both mixes at half:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Arpeggiated, slowest | Modulated, slowest | Modulated, four notes every block, slowest | Both engines changing, slowest | Effect knobs moving too, slowest |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Noise, no resonator | 2,093 | 2,256 | 2,334 | 2,302 | 2,279 | 2,153 | 2,367 | 6,258 | 6,636 |
| Saw, no resonator | 2,496 | 2,700 | 2,806 | 2,718 | 2,669 | 2,615 | 2,832 | 6,585 | 6,960 |
| Mallet, no resonator | 2,161 | 2,443 | 2,568 | 2,498 | 2,398 | 2,351 | 2,588 | 6,386 | 6,689 |
| FM, no resonator | 2,353 | 2,509 | 2,610 | 2,556 | 2,530 | 2,413 | 2,630 | 6,507 | 6,861 |
| Wavetable, no resonator | 2,397 | 2,558 | 2,779 | 2,723 | 2,648 | 2,469 | 2,804 | 6,497 | 6,843 |
| Additive, no resonator | 2,382 | 2,703 | 2,712 | 2,672 | 2,643 | 2,593 | 2,810 | 6,612 | 6,956 |
| Noise into string | 2,610 | 2,999 | 3,187 | 3,129 | 3,000 | 2,727 | 3,217 | 7,136 | 7,555 |
| Saw into string | 3,013 | 3,449 | 3,609 | 3,543 | 3,412 | 3,166 | 3,668 | 7,473 | 7,856 |
| Mallet into string | 2,691 | 3,082 | 3,390 | 3,354 | 3,226 | 2,939 | 3,448 | 7,188 | 7,582 |
| FM into string | 2,867 | 3,250 | 3,440 | 3,400 | 3,266 | 2,974 | 3,472 | 7,374 | 7,784 |
| Wavetable into string | 2,896 | 3,296 | 3,581 | 3,552 | 3,408 | 3,005 | 3,627 | 7,360 | 7,756 |
| Additive into string | 2,884 | 3,430 | 3,534 | 3,469 | 3,353 | 3,143 | 3,631 | 7,476 | 7,876 |
| Noise into modal | 3,278 | 5,487 | 5,558 | 5,529 | 5,445 | 5,349 | 5,556 | 7,425 | 7,772 |
| Saw into modal | 3,685 | 5,870 | 5,980 | 5,939 | 5,854 | 5,775 | 5,982 | 7,771 | 8,124 |
| Mallet into modal | 3,359 | 5,609 | 5,756 | 5,755 | 5,705 | 5,589 | 5,844 | 7,541 | 7,829 |
| FM into modal | 3,537 | 5,671 | 5,778 | 5,793 | 5,696 | 5,569 | 5,790 | 7,663 | 8,014 |
| Wavetable into modal | 3,565 | 5,709 | 5,931 | 5,955 | 5,841 | 5,599 | 5,937 | 7,637 | 7,998 |
| Additive into modal | 3,557 | 5,859 | 5,896 | 5,896 | 5,795 | 5,755 | 5,970 | 7,753 | 8,122 |
| Noise into filter | 2,509 | 2,760 | 2,852 | 2,819 | 2,859 | 2,679 | 2,944 | 6,755 | 7,098 |
| Saw into filter | 2,904 | 3,224 | 3,302 | 3,217 | 3,217 | 3,126 | 3,347 | 7,065 | 7,459 |
| Mallet into filter | 2,568 | 2,937 | 3,120 | 3,095 | 3,011 | 2,868 | 3,161 | 6,844 | 7,137 |
| FM into filter | 2,741 | 3,024 | 3,079 | 3,042 | 3,053 | 2,919 | 3,122 | 6,975 | 7,312 |
| Wavetable into filter | 2,768 | 3,026 | 3,265 | 3,210 | 3,116 | 2,943 | 3,279 | 6,958 | 7,300 |
| Additive into filter | 2,761 | 3,183 | 3,184 | 3,142 | 3,162 | 3,080 | 3,297 | 7,100 | 7,430 |
| Noise into comb | 2,774 | 3,190 | 3,468 | 3,497 | 3,304 | 2,933 | 3,566 | 7,384 | 7,730 |
| Saw into comb | 3,176 | 3,639 | 3,922 | 3,919 | 3,682 | 3,389 | 4,036 | 7,707 | 8,087 |
| Mallet into comb | 2,839 | 3,424 | 3,727 | 3,690 | 3,531 | 3,185 | 3,845 | 7,502 | 7,785 |
| FM into comb | 3,030 | 3,448 | 3,762 | 3,740 | 3,557 | 3,191 | 3,829 | 7,618 | 7,980 |
| Wavetable into comb | 3,059 | 3,476 | 3,911 | 3,893 | 3,678 | 3,238 | 3,979 | 7,610 | 7,966 |
| Additive into comb | 3,047 | 3,633 | 3,835 | 3,822 | 3,650 | 3,366 | 3,977 | 7,706 | 8,077 |
| Noise into tube | 2,849 | 3,341 | 3,499 | 3,527 | 3,308 | 2,992 | 3,604 | 7,438 | 7,786 |
| Saw into tube | 3,119 | 3,662 | 3,776 | 3,808 | 3,587 | 3,328 | 3,940 | 7,739 | 8,148 |
| Mallet into tube | 2,782 | 3,440 | 3,556 | 3,555 | 3,396 | 3,073 | 3,724 | 7,569 | 7,825 |
| FM into tube | 2,975 | 3,465 | 3,613 | 3,652 | 3,439 | 3,124 | 3,725 | 7,667 | 8,026 |
| Wavetable into tube | 3,004 | 3,499 | 3,779 | 3,818 | 3,586 | 3,138 | 3,901 | 7,667 | 7,987 |
| Additive into tube | 2,991 | 3,642 | 3,703 | 3,725 | 3,517 | 3,287 | 3,804 | 7,779 | 8,132 |

A change is to every pair with another exciter and another resonator, with the macros
still, moving and modulated. Modulated is a route to every destination: a fast
LFO to the six macros and the pitch, the envelope to the level. Arpeggiated is
four keys over three octaves at 250 BPM and the shortest step. The last column
moves the macros together with the delay time and tone and the reverb decay and
tone, also while both engines change, which is the worst there is: 8,148, or 81%
of the time there is. Without the effects' knobs the worst is 7,779. A held note
with effects costs about 1,700 more than without: 430 for the delay and 1,200 for
the reverb, each measured by itself. The figures leave out USB, MIDI and the
screen.

Notes that start or end between two samples cost the coefficients of one: the
voice computes them when it renders the next sample.

A modal resonator costs twice as much while its macros move, by a knob or by the
modulation, since every mode's coefficients are computed again each 32 samples.
An LFO moves them for as long as a note sounds, so this is what such a patch
costs, not a passing peak. If that is needed back, keep the mode ratios and their
logarithms while Structure stands still.

With no resonator a modulated engine stays within 200 cycles of the held one.

### Budget for new engines

At most 8,000 cycles for the audio of a block, so that the rest is left for USB,
MIDI and the screen: 1,700 of them for effects, 6,300 for the voice.
The voice is at its most expensive while both engines change, when two exciters
and two resonators run. So the limits are such that two of each fit, with the modal
resonator as one of the two resonators:

| Per engine, cycles per sample, slowest block | At most | Today |
| --- | --- | --- |
| Exciter: its case with no resonator | 900 | saw, 997; additive, 947; wavetable, 907 |
| Resonator: what it adds to that | 1,300 | comb, 1,285; tube, 1,267; string, 939; filter, 586 |
| Modal resonator alone may add | 3,200 | 3,287 |

`2 x 900 + 3,200 + 1,300 = 6,300`. The most expensive engines there are add up
to `2 x 997 + 3,287 + 1,285 = 6,566` on paper; measured, the voice takes at most
6,155. The saw and additive exciters are over with their macros moving,
arpeggiated or with four notes in every block, the wavetable only with the
notes; with a route to every destination and four notes they take up to 1,119. A
second resonator as expensive as the modal one would first need a change of engine to
cost less. The effects take up to 1,740 of their 1,700 in a slowest block, and
the audio in all stays under 8,000 unless the effects' knobs turn while both
engines change (8,148). A resonator must also fit the delay memory there is now. An
engine is in budget when `bench-chimera` says so on the board, not by a desktop
figure.

The saw, additive and wavetable exciters, the comb and the modal resonator are at
their limits or over, and all of it depends on how the compiler lays out the
voice, which moved figures of engines that did not change by up to 100 cycles.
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
cargo run --release -p synth-tools --bin chimera_loudness -- --max-spread 25
```

## Factory patches

`FACTORY_PATCHES` are 22 patches in the folders Bass, Lead, Wind, Keys, Pluck,
Mallet, Pad and Arp, with every exciter and every resonator in at least one. They are
constants of the crate, so a host needs neither files nor `serde` to have them;
the desktop app writes them into its library's read-only `Factory` folder.

`tests/factory.rs` checks that each one stays finite and under 0.9 of full
scale (held keys too, for 10 s at the keys where pads build up), falls silent
after its keys, that no controller detunes it, that a bass is heard at the
pitch of its key, and that they are within 7 dB of each other
(5.7 dB now: loudest 100 ms, K-weighted, mean of notes 36, 48 and 60, velocity
0.8). After a change of an engine, a macro law or a patch, run it with
`--nocapture` for the levels, and listen:

```bash
cargo run --release -p synth-tools --bin chimera_render -- --factory
```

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

A host without files stores a `NamedPatch`: `encode` makes 356 bytes of the name
and every parameter in the order of `ParamId`, and `decode` reads them back by the
same rules. The layout is in [`src/record.rs`](src/record.rs) and is frozen too; the
Daisy firmware keeps its user patches so.

`tests/freeze.rs` holds the list
([`params-v1.txt`](tests/golden/params-v1.txt)) and a patch with no value at its
default ([`patch-v1.chimera`](tests/golden/patch-v1.chimera)). Add to them; do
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

A sequencer: pattern messages are ignored. The modulation reaches no
setting of the arpeggiator, the effects or of a single engine.

## Tests

Run them in release mode: they render a lot of audio.

```bash
RUST_MIN_STACK=16777216 cargo test --release -p synth-chimera
make test-chimera-matrix   # every build shape, the Daisy's included; also in CI
cargo build -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite --target thumbv7em-none-eabihf
```
