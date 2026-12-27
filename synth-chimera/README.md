# synth-chimera

Chimera (a working name), a mono synth built on [`synth-core`](../synth-core).
One engine makes an excitation, a second one resonates it, and both can be
swapped. `#![no_std]`.
*Layer: instruments. See the [workspace map](../docs/src/sdk/workspace.md).*

```text
[ Exciter ] -> [ Body ] -> [ Amp ]
```

[`synth-desktop-chimera`](../synth-desktop-chimera) is its desktop app.
`synth-tools`' `chimera_render` writes WAV demos.

| File | Contents |
| --- | --- |
| [`engine.rs`](src/engine.rs) | `SynthEngine`: `ControlMessage`s and notes in, audio out, around the shared `NotePlayer` (the last key plays; it strikes, or with Legato moves the pitch) |
| [`param.rs`](src/param.rs), [`global_param.rs`](src/global_param.rs) | `ParamId` and `PARAMS`, the parameters of a patch; `GlobalParam` and `GLOBAL_PARAMS`, those of the instrument |
| [`patch.rs`](src/patch.rs) | `Patch`, and `PatchFile`, its versioned file form (feature `serde`) |
| [`macros.rs`](src/macros.rs) | What the 0 to 1 of a knob means in hertz and seconds, and its smoothing |
| [`voice/`](src/voice) | The scalar voice: exciter and body sections, engine changes, silence detection |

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
| Wavetable | Lowpass, then treble boost | Through eight waves: glass, "ee", "ah", narrow pulse, organ, near sine, square, saw | Burst to held tone |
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
into tables: eight waves, each in nine mip levels of half the harmonics of the
one before, from 256. The level that plays has nothing above half the sample
rate, and a new level fades in over a control period. All partials start at
phase 0, so a table holds half a period: 29 kB of 16-bit samples in all, read as
a Catmull-Rom spline. What is at no harmonic stays 50 dB under the wave
(`little_of_the_waves_folds_back`).

The **additive** exciter adds 28 sines, recursive oscillators after Gordon and
Smith, weighed as a saw through the other exciters' tone. Below Shape 1 they
stretch apart as on a stiff string, up to `B` = 0.02. Partials fade out before
20 kHz (less at 44.1 kHz), so nothing folds back (`nothing_folds_back`, under
-70 dB). 28 is what the Daisy affords: a low note is duller than a saw's, with
nothing above 1.1 kHz at 41 Hz. A new frequency comes at once, a new level in
steps of 8 samples.

## Bodies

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
more of the exciter than the other bodies do. How far a burst of noise moves one
narrow resonance is up to chance, by 20 dB and more, so a pluck with noise also
knocks: a short thud, the same each time. The second resonance rings for 3 to 90%
of the time that the first does, by Brightness: a strike leaves nothing to hear of
one that ends at once, however loud it is.

The **comb** is two feedback delays side by side, each with a lowpass and half of
the delay memory of the body. It has no strike position and no stiffness. A note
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

## Memory

Nothing allocates. The host gives the engine its delay memory,
`delay_memory_len(sample_rate)` samples: room for two bodies tuned to the lowest
MIDI note with the pitch wheel down, 53 kB at 48 kHz.

## Cost on the Daisy

Cycles per sample at 48 kHz, of 10,000, measured on a Daisy Seed on 2026-12-26
with `make -C hardware/daisy bench-chimera-micro-1`: one voice, delay memory in
SDRAM, blocks of 32 frames. Each figure is the average over 512 blocks, except
where it says slowest block.

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- |
| Noise, no body | 411 | 427 | 452 | 547 | 4,505 |
| Saw, no body | 722 | 830 | 815 | 883 | 4,826 |
| Mallet, no body | 438 | 563 | 587 | 653 | 4,634 |
| FM, no body | 613 | 617 | 655 | 765 | 4,732 |
| Wavetable, no body | 600 | 603 | 741 | 844 | 4,717 |
| Additive, no body | 644 | 809 | 772 | 874 | 4,830 |
| Noise into string | 930 | 1,207 | 1,301 | 1,406 | 5,384 |
| Saw into string | 1,355 | 1,668 | 1,725 | 1,836 | 5,707 |
| Mallet into string | 1,002 | 1,266 | 1,479 | 1,531 | 5,424 |
| FM into string | 1,178 | 1,448 | 1,541 | 1,649 | 5,611 |
| Wavetable into string | 1,154 | 1,421 | 1,621 | 1,724 | 5,587 |
| Additive into string | 1,199 | 1,616 | 1,636 | 1,740 | 5,709 |
| Noise into modal | 1,587 | 3,610 | 3,545 | 3,640 | 5,666 |
| Saw into modal | 1,934 | 4,023 | 3,953 | 4,054 | 5,985 |
| Mallet into modal | 1,626 | 3,753 | 3,655 | 3,721 | 5,783 |
| FM into modal | 1,789 | 3,779 | 3,756 | 3,859 | 5,897 |
| Wavetable into modal | 1,781 | 3,811 | 3,855 | 3,958 | 5,871 |
| Additive into modal | 1,819 | 3,998 | 3,866 | 3,967 | 5,985 |
| Noise into filter | 800 | 912 | 942 | 1,045 | 4,968 |
| Saw into filter | 1,152 | 1,366 | 1,403 | 1,438 | 5,288 |
| Mallet into filter | 824 | 1,039 | 1,100 | 1,170 | 5,097 |
| FM into filter | 977 | 1,110 | 1,146 | 1,224 | 5,195 |
| Wavetable into filter | 971 | 1,081 | 1,248 | 1,337 | 5,172 |
| Additive into filter | 1,007 | 1,305 | 1,233 | 1,339 | 5,294 |
| Noise into comb | 1,024 | 1,346 | 1,617 | 1,734 | 5,621 |
| Saw into comb | 1,513 | 1,832 | 2,075 | 2,200 | 5,934 |
| Mallet into comb | 1,129 | 1,635 | 1,766 | 1,880 | 5,749 |
| FM into comb | 1,323 | 1,606 | 1,880 | 1,998 | 5,848 |
| Wavetable into comb | 1,319 | 1,581 | 1,995 | 2,087 | 5,826 |
| Additive into comb | 1,316 | 1,779 | 1,953 | 2,056 | 5,941 |
| Noise into tube | 1,135 | 1,515 | 1,679 | 1,780 | 5,666 |
| Saw into tube | 1,457 | 1,853 | 1,978 | 2,085 | 5,983 |
| Mallet into tube | 1,122 | 1,645 | 1,683 | 1,799 | 5,786 |
| FM into tube | 1,300 | 1,650 | 1,815 | 1,914 | 5,893 |
| Wavetable into tube | 1,278 | 1,627 | 1,898 | 2,000 | 5,871 |
| Additive into tube | 1,296 | 1,809 | 1,898 | 1,996 | 5,985 |

With a damped stereo delay and the Micro's reverb (FDN 8) after the voice:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- |
| Noise into string | 2,584 | 2,870 | 3,006 | 3,100 | 7,032 |
| Saw into string | 3,011 | 3,331 | 3,414 | 3,517 | 7,374 |
| Mallet into string | 2,654 | 2,935 | 3,217 | 3,202 | 7,106 |
| FM into string | 2,831 | 3,095 | 3,216 | 3,330 | 7,260 |
| Wavetable into string | 2,810 | 3,101 | 3,323 | 3,399 | 7,258 |
| Additive into string | 2,847 | 3,291 | 3,323 | 3,416 | 7,352 |
| Noise into modal | 3,239 | 5,265 | 5,222 | 5,336 | 7,324 |
| Saw into modal | 3,577 | 5,688 | 5,636 | 5,743 | 7,629 |
| Mallet into modal | 3,271 | 5,406 | 5,340 | 5,389 | 7,449 |
| FM into modal | 3,437 | 5,456 | 5,428 | 5,525 | 7,553 |
| Wavetable into modal | 3,430 | 5,458 | 5,534 | 5,631 | 7,531 |
| Additive into modal | 3,466 | 5,647 | 5,542 | 5,641 | 7,645 |
| Noise into filter | 2,447 | 2,590 | 2,626 | 2,722 | 6,613 |
| Saw into filter | 2,798 | 3,044 | 3,068 | 3,126 | 6,942 |
| Mallet into filter | 2,470 | 2,694 | 2,771 | 2,854 | 6,736 |
| FM into filter | 2,624 | 2,782 | 2,797 | 2,903 | 6,858 |
| Wavetable into filter | 2,613 | 2,761 | 2,910 | 3,031 | 6,828 |
| Additive into filter | 2,657 | 2,969 | 2,909 | 3,010 | 6,962 |
| Noise into comb | 2,677 | 3,025 | 3,305 | 3,416 | 7,281 |
| Saw into comb | 3,176 | 3,512 | 3,745 | 3,872 | 7,585 |
| Mallet into comb | 2,788 | 3,288 | 3,558 | 3,536 | 7,414 |
| FM into comb | 2,981 | 3,286 | 3,573 | 3,674 | 7,507 |
| Wavetable into comb | 2,976 | 3,259 | 3,689 | 3,758 | 7,508 |
| Additive into comb | 2,971 | 3,468 | 3,669 | 3,735 | 7,584 |
| Noise into tube | 2,788 | 3,199 | 3,345 | 3,462 | 7,309 |
| Saw into tube | 3,110 | 3,538 | 3,643 | 3,766 | 7,626 |
| Mallet into tube | 2,775 | 3,301 | 3,346 | 3,462 | 7,431 |
| FM into tube | 2,951 | 3,326 | 3,488 | 3,603 | 7,536 |
| Wavetable into tube | 2,936 | 3,324 | 3,573 | 3,671 | 7,556 |
| Additive into tube | 2,948 | 3,484 | 3,560 | 3,667 | 7,656 |

A change is to every pair with another exciter and another body, with the macros
still and moving. The delay and reverb alone take 1,684. The engine takes 8 kB
besides its delay memory; moving that memory to DTCM changes these by less than 2%.
The worst of all these is 77% of the time there is. The figures leave out USB,
MIDI and the screen.

Notes that start or end between two samples cost the coefficients of one: the
voice computes them when it renders the next sample.

A modal body costs twice as much while its macros move, since every mode's
coefficients are computed again each 32 samples. If modulation needs that back,
keep the mode ratios and their logarithms while Structure stands still.

### Budget for new engines

At most 8,000 cycles for the audio of a block, so that the rest is left for USB,
MIDI, the screen and modulation: 1,700 of them for effects, 6,300 for the voice.
The voice is at its most expensive while both engines change, when two exciters
and two bodies run. So the limits are such that two of each fit, with the modal
body as one of the two bodies:

| Per engine, cycles per sample, slowest block | At most | Today |
| --- | --- | --- |
| Exciter: its case with no body | 900 | saw, 883 |
| Body: what it adds to that | 1,300 | comb, 1,317; tube, 1,233; string, 953; filter, 555 |
| Modal body alone may add | 3,200 | 3,171 |

`2 x 900 + 3,200 + 1,300 = 6,300`. The comb is 17 over its share, but the four
most expensive engines there are still fit: `2 x 883 + 3,171 + 1,317 = 6,254`. A second
body as expensive as the modal one would first need a change of engine to cost
less. A body must also fit the delay memory there is now. An engine is in budget
when `bench-chimera` says so on the board, not by a desktop figure.

The saw exciter, the comb and the modal body are at their limits, and
all of it depends on how the compiler lays out the voice, which moved figures of
engines that did not change by up to 100 cycles. So after adding an engine, compare the
whole table, not only its rows. Four things keep the rest near what it was: what
a new engine runs stays out of line, engines are built out of line, the body
section calls its engines without a closure (the compiler may put one in slow
memory, for 60 cycles a sample), and the sections and slots of the voice hold
their engines last ([`exciter.rs`](src/voice/exciter.rs),
[`slots.rs`](src/voice/slots.rs)).

## Loudness

The macros change the sound, not the level: a body makes up for how long a burst
is, how long it rings itself, how many modes it has and how far the exciter is
filtered. With a body, notes 24 to 96 with one macro at a time across its range
stay within 23 dB for each pair of engines, struck or held, and within 25 dB for
all of them together (loudest 100 ms, K-weighted). Most of that is what a short,
dull or very low note loses by nature. A damper only takes away: the exciter does
not make up for the shorter ring of a released note. Check it after a change of
an engine or a macro law:

```bash
cargo run --release -p synth-tools --bin chimera_loudness -- --max-spread 25
```

## Engine changes

A voice has two slots for bodies, each with its own delay memory. When the
engine changes under a held note, the two crossfade in 30 ms. When a note
starts on another engine, that engine is heard in full at once, and the old
body fades out alone.

## Playing

| | |
| --- | --- |
| Velocity | Louder over about 20 dB; a soft key is also duller: a lower Colour, or for the mallet a longer contact |
| Glide | Up to 2 seconds from key to key, at an even speed in semitones |
| Legato | Off: every key strikes. On: a key pressed while another is held moves the pitch without a strike, and only then does it glide |
| Damper | How long a released body rings: 12 seconds at 0, 0.4 by default, 0.05 at 1 |
| Pitch bend | Two semitones either way |
| Strike position | From near the middle with a low Colour to near the end with a high one, for the string and the modal body |

## Not there yet

The other wheels, modulation and MIDI clock messages are ignored.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test --release -p synth-chimera
RUST_MIN_STACK=16777216 cargo test --release -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite,serde
cargo build -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite --target thumbv7em-none-eabihf
```
