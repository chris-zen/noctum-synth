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
`synth_core::dsp::resonator` (string, modal). They take hertz and seconds and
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
| Noise, no body | 411 | 428 | 452 | 544 | 4,420 |
| Saw, no body | 727 | 846 | 820 | 887 | 4,741 |
| Mallet, no body | 437 | 562 | 585 | 650 | 4,539 |
| FM, no body | 612 | 616 | 655 | 760 | 4,649 |
| Wavetable, no body | 599 | 607 | 741 | 840 | 4,627 |
| Additive, no body | 642 | 808 | 769 | 869 | 4,748 |
| Noise into string | 952 | 1,208 | 1,310 | 1,410 | 5,306 |
| Saw into string | 1,346 | 1,659 | 1,716 | 1,826 | 5,627 |
| Mallet into string | 1,003 | 1,264 | 1,468 | 1,522 | 5,345 |
| FM into string | 1,177 | 1,439 | 1,537 | 1,637 | 5,533 |
| Wavetable into string | 1,153 | 1,421 | 1,618 | 1,719 | 5,514 |
| Additive into string | 1,198 | 1,619 | 1,632 | 1,735 | 5,633 |
| Noise into modal | 1,584 | 3,608 | 3,537 | 3,640 | 5,306 |
| Saw into modal | 1,953 | 4,025 | 3,943 | 4,041 | 5,629 |
| Mallet into modal | 1,624 | 3,750 | 3,652 | 3,713 | 5,353 |
| FM into modal | 1,785 | 3,774 | 3,745 | 3,845 | 5,535 |
| Wavetable into modal | 1,777 | 3,823 | 3,855 | 3,956 | 5,515 |
| Additive into modal | 1,816 | 3,995 | 3,861 | 3,960 | 5,639 |

With a damped stereo delay and the Micro's reverb (FDN 8) after the voice:

| | Held note | All macros moving, slowest | A note every block, slowest | Four notes every block, slowest | Both engines changing, slowest |
| --- | --- | --- | --- | --- | --- |
| Noise into string | 2,556 | 2,854 | 2,951 | 3,053 | 6,915 |
| Saw into string | 2,957 | 3,272 | 3,348 | 3,454 | 7,241 |
| Mallet into string | 2,608 | 2,898 | 3,152 | 3,155 | 6,954 |
| FM into string | 2,788 | 3,080 | 3,153 | 3,264 | 7,147 |
| Wavetable into string | 2,761 | 3,035 | 3,285 | 3,357 | 7,110 |
| Additive into string | 2,808 | 3,241 | 3,319 | 3,358 | 7,262 |
| Noise into modal | 3,184 | 5,213 | 5,187 | 5,272 | 6,942 |
| Saw into modal | 3,555 | 5,643 | 5,573 | 5,679 | 7,247 |
| Mallet into modal | 3,222 | 5,363 | 5,278 | 5,332 | 6,977 |
| FM into modal | 3,388 | 5,403 | 5,369 | 5,467 | 7,155 |
| Wavetable into modal | 3,377 | 5,425 | 5,494 | 5,590 | 7,118 |
| Additive into modal | 3,416 | 5,598 | 5,493 | 5,592 | 7,239 |

A change is to every pair with another exciter and another body, with the macros
still and moving. The delay and reverb alone take 1,613. The engine takes 8 kB
besides its delay memory; moving that memory to DTCM changes these by less than 2%.
The worst of all these is 73% of the time there is. The figures leave out USB,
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
| Exciter: its case with no body | 900 | saw, 887 |
| Body: what it adds to that | 1,300 | saw, 939 |
| Modal body alone may add | 3,200 | 3,154 |

`2 x 900 + 3,200 + 1,300 = 6,300`. A second expensive body would first need a
change of engine to cost less. A body must also fit the delay memory there is
now. An engine is in budget when `bench-chimera` says so on the board, not by a
desktop figure.

The saw exciter and the modal body are close to their limits, and all of it
depends on how the compiler lays out the voice, which moved figures of engines
that did not change by up to 100 cycles. So after adding an engine, compare the
whole table, not only its rows. Three things keep the rest near what it was:
what a new engine runs stays out of line, engines are built out of line, and the
sections and slots of the voice hold their engines last
([`exciter.rs`](src/voice/exciter.rs), [`slots.rs`](src/voice/slots.rs)).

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
| Strike position | From near the middle with a low Colour to near the end with a high one, for both bodies |

## Not there yet

The other wheels, modulation and MIDI clock messages are ignored.

## Tests

```bash
RUST_MIN_STACK=16777216 cargo test -p synth-chimera
RUST_MIN_STACK=16777216 cargo test --release -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite,serde
cargo build -p synth-chimera --no-default-features --features wide-1,voice-block-1,fast-math,filter-ota-lite --target thumbv7em-none-eabihf
```
