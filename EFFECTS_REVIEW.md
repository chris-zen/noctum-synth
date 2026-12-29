# Effects review

Scope: `noctum-core/src/effects.rs` (all 13 algorithms, delay memory, modulation
smoothing), the output `LookaheadLimiter`, and how `noctum-hesper` (`rev2/layer.rs`,
`rev2/engine.rs`, `rev2/voice/mod.rs`, `rev2/param_spec.rs`) and the hosts
(desktop `audio_render.rs`, Daisy `main.rs`) size and drive it. Reviewed at
`d601ac4b`.

Evidence comes from three places:

- **Probes:** ignored tests in `noctum-core/src/effects.rs` `mod review_probes`. All seven
  fail today. Run them with
  `RUST_MIN_STACK=16777216 cargo test -p noctum-core --lib review_probes -- --ignored`.
- **Host timing:** a throwaway loop of 2 M samples per effect in a release test build, on an
  Apple M1 Max. It is not committed.
- **Code reading:** where neither of the above was practical; each such finding says so.

- **Daisy timing:** a production `bench-dsp` effect sweep on a Micro 4 board (below).

## Status

Fixed since the review was written. Each fix has a regression test: the former probe,
now no longer ignored, or a new test.

- **H1:** non-finite input samples are replaced with silence before any effect state,
  and delay memory writes discard NaN. Test: `one_nan_input_does_not_latch_in_effect_state`.
- **M3:** the flanger depth range is now 0.2–2.9 ms around the 3 ms centre, so the
  sweep bottom stays at 0.1 ms. The deepest sweep is shallower than before (it was
  5 ms, partly stuck at the minimum). Test: `flanger_sweep_never_reaches_the_minimum_delay`.
- **M4:** effect modulation is averaged over the layer's sounding lanes only. Test:
  `fx_modulation_depth_does_not_depend_on_voice_count` in `noctum-hesper`. It gives
  0.25 for one voice and 0.5 for all voices on the old code.
- **L2:** the behaviour is kept and documented: halving keeps a straight, dotted or
  triplet division on the beat grid. See `param_spec.rs` and
  `modulation-effects.md`.
- **L5:** the tracked Ring Mod carrier is capped at 0.45·fs.
- **L7:** the HP Filter's `resonance_gain` is renamed `output_gain`.
- **L8:** the Daisy firmware sizes effects memory from the internal DSP rate. That
  saves 384 KB of SDRAM on the default Micro 4 build.

- **D1, D2 (structure):** the DSP now lives in `noctum-core/src/dsp/effects/` as
  generic blocks:

  | Block | Used by |
  | --- | --- |
  | `MonoFeedbackDelay`, `StereoFeedbackDelay` | the three delays |
  | `SweptDelay` | chorus and flanger |
  | `StereoPhaser` | the three phasers |
  | `Reverb` | Reverb |
  | `RingModulator` | Ring Mod |
  | `Saturator` | Distortion |
  | `StereoHighPass` | HP Filter |

  Each block takes samples, milliseconds, hertz and gains. `EffectType`,
  `EffectParams`, the two-knob curves, clock sync and the selector moved to
  `noctum-hesper/src/instrument/effects.rs`. The test `noctum-hesper/tests/effects_golden.rs`
  shows the move is bit-for-bit. Its hashes were pinned before the move. Only the
  mono delay's feedback was reordered beforehand (one rounding step), so the blocks
  share one form.

- **H2, D4:** every algorithm's wet signal is now the processed signal only; the
  flanger no longer adds dry. The phaser and the flanger scale their input by
  `1 - feedback`, so their feedback loops have unity gain at DC and at the comb peaks.
  Their notches are deepest at mix 0.5. Tests: `phaser_feedback_does_not_boost_low_frequencies_beyond_6_db`
  and `flanger_full_mix_does_not_boost_beyond_6_db`.
- **M1:** mix is smoothed per sample, and the two knobs once per control tick, each
  with its modulation (5 ms). Turning the effect on or off, or changing its type,
  fades the wet signal out over 10 ms, switches and resets the algorithm while it is
  silent, and fades it back in. Tests: `enabling_an_effect_does_not_step_the_output`,
  `mix_change_does_not_step_the_output`, `knob_change_does_not_step_the_output` and
  `changing_the_effect_type_does_not_step_the_output`.
- **M2:** the blocks take corners in hertz: the Distortion tone, the Reverb tail
  low-pass, the bucket-brigade repeats and the phaser sweep. The Rev2 curves are the
  hertz equivalents of the former 48 kHz coefficients, so desktop sound is close to
  before. The phaser's stages are bilinear transforms of an analogue all-pass
  (`c = (1 - t)/(1 + t)`, `t = π·f/fs`). Matching only each stage's quarter-cycle
  frequency moved the notches at 24 kHz, because 10 kHz sits near Nyquist there.
  Tests: `distortion_tone_time_constant_does_not_depend_on_sample_rate` and
  `phaser_response_does_not_depend_on_sample_rate`.
- **D3, M5:** each algorithm turns the smoothed knobs into its settings once per
  control tick (`prepare`); the per-sample path uses them as given. The HP Filter's
  power function, the delay-time and sync arithmetic and the tone conversions run at
  control rate. The golden test's 24 kHz case uses the Daisy's control divisor of 8,
  so that path is pinned too. The hashes were re-pinned for this change.

  *Cost on the Daisy* (Micro 4, divisor 8, instruction cache off so image layout
  does not move the numbers; cycles per DSP sample over the effects-off baseline):

  | Effect | Before | After |
  | --- | ---: | ---: |
  | HP Filter, LFO on Param 1 | 564 | 367 |
  | Phasers, Ring Mod, Delay Mono, Flanger 2 | | +27 to +34 |
  | Chorus, Flanger 1, HP Filter (static) | | +57 to +58 |
  | DDL Stereo, Bucket Brigade Delay | | +84 to +102 |
  | Reverb, Distortion | | +117 |

  The added cost is the per-sample mix smoother and wet ramp, plus `prepare` on
  every tick even when nothing moved. Skipping `prepare` when its inputs are unchanged
  belongs to the performance work. With the cache on, the same comparison moved by
  +2,000 to +7,000 cycles per block, which is within the 3–5 % layout noise.

- **Daisy performance:** every change below is bit-exact; the golden test is
  unchanged.

  - Delay reads no longer divide: the read position is within one length of the
    memory, so one compare wraps it, and truncation is the floor.
  - A delay reads once, not twice, when no delay-time crossfade is running.
  - The Reverb's fourteen lines share one write cursor, since they always agree.
  - `prepare` returns at once when the knobs have settled and nothing it reads has
    moved.
  - Each algorithm's per-sample code is out of line. Inlined, `EffectsState::next`
    was 8.6 KB and saved every floating-point register on every call.

  Measured with `NOCTUM_BENCH_ONLY=effects-alone`, a new bench mode that times the
  effect section without voices (Micro 4, caches on, divisor 8). Cycles per DSP
  sample, loop included:

  | Effect | Before | After |
  | --- | ---: | ---: |
  | Effect off (loop only) | 74 | 60 |
  | Delay Mono | 648 | 502 |
  | DDL Stereo | 1,032 | 745 |
  | Bucket Brigade Delay | 1,060 | 767 |
  | DDL Stereo, Param 1 modulated | 1,065 | 991 |
  | Chorus | 688 | 640 |
  | Flanger 1 / 2 | 722 / 720 | 672 / 672 |
  | Reverb | 1,391 | 1,328 |
  | Phasers | about 596 | about 583 |
  | HP Filter | 243 | 210 |
  | Ring Mod, Distortion | 320, 348 | 312, 353 |

  The full-engine sweep with the instruction cache off agrees for the delays (−17
  to −27 %) and the Reverb (−14 %). It shows the phasers 14 % slower: with the cache
  off, the new out-of-line call costs uncached fetches.

  *Where the rest of the time goes:* computation, not memory. Effects memory in D2
  SRAM (internal but uncached) changed nothing against cached SDRAM. A 64 KB buffer
  in DTCM saved 20 % on the Reverb and about 10 % on the delays, but the 192 KB pool
  does not fit there, and AXI SRAM has about that much free beside the code. The
  Reverb still costs about 70 cycles per line in DTCM, mostly index arithmetic and
  bounds checks. The fixed path through `EffectsState::next` is about 100 short
  instructions (validity checks, clamps, smoothers, the wet ramp), with no single
  culprit.

- **D5:** fixed, and it was a bug, not just dead weight. The engine sends a type
  change alone, so after choosing another algorithm the effect ran on that
  algorithm's last knobs while the patch, and the panel, showed its own. The effect
  section now holds one set of knobs, as the patch does, and only the selected
  algorithm's state, built afresh when it becomes active. That state is 544 bytes
  per layer instead of 1,544; per-sample cost is unchanged within noise. The
  algorithm fading out after a type change keeps its last settings, so the new
  knobs don't bend it during its last 10 ms.

- **L1:** the chorus caps its delay's rate of change at 0.03, so its pitch swings
  at most about half a semitone either way. Above about 0.37 Hz the whole depth range
  shrinks with the rate, so Param 2 keeps its full travel. At the fastest rate and
  deepest setting the swing used to be about +8/−17 semitones.
- **L3:** the Bucket Brigade Delay now glides to a new delay time: one read head,
  smoothed by a one-pole at 8 Hz and limited to half a sample per sample, so the
  repeats bend in pitch by at most −7/+7 semitones as an analogue delay's do, and an
  LFO sweeps the time instead of stepping it. The block is
  `DelayTimeGlide`, chosen with `StereoFeedbackDelaySettings::time_glide_hz`. DDL
  Stereo and Delay Mono keep the 35 ms crossfade, as digital delays; the docs and
  the MCP guide now say which does which.
- **L4:** the reverb's diffusers are true all-passes (store `x + 0.5·d`, output
  `d − 0.5·stored`); a test checks one stage passes exactly the energy of an
  impulse. Freeverb's form added 7/3 in power per stage, about 11 dB over three, so
  the output gain rises from 0.7 to 2.5 and the tail keeps its level to within 3 %.
- **L6:** the distortion's `tanh` is first-order antiderivative antialiased, with
  `ln cosh` written as `|x|` plus a small remainder so the difference stays exact in
  float32. Against plain `tanh` at drive 41 it removes 19–23 dB of the folded
  harmonics below 8 kHz, where they are most audible; folds close to Nyquist drop
  only about 5 dB. It costs the Daisy 796 cycles per sample against 331 before, an
  exponential and a logarithm per channel; that is still under the delays and the
  Reverb.

The golden hashes of Chorus, Bucket Brigade Delay, Reverb and Distortion, and the
engine regression hash (its patch uses Chorus), are re-pinned for these changes.

No findings remain open.

## Findings, by severity

### High

**H1. One NaN sample latches in almost every effect until the effect is reset.**
`effects.rs:1266` (`DelayBuffer::write`) and `effects.rs:1488` (`reverb_write`) clamp
with `f32::clamp`, which passes NaN through. Recursive state then carries it forever:
feedback delays, phaser all-pass and feedback state (`effects.rs:1300`), one-pole tone
states (BBD, reverb damping, distortion), and the high-pass filter.
*Evidence:* probe `one_nan_input_does_not_latch_in_effect_state` feeds one NaN, waits 2 s,
then checks the next 2 s. Every type except Chorus (no feedback) and Ring Mod (no state)
still outputs NaN. The delays emit a NaN spike once per repeat, indefinitely. Only changing
the effect type or toggling enable recovers. The limiter after it (`lookahead_limiter.rs`)
passes NaN too: `NaN > ceiling` is false.
*Why it matters:* one upstream NaN (a filter blow-up, or a bad modulation value) becomes a
permanently broken patch instead of a one-sample glitch.
*Fix:* sanitise once at the effect input, for example `if !x.is_finite() { x = 0.0 }`
(two compares per sample). Also make the write clamp NaN-safe with `max(-2).min(2)` and the
NaN check, so the state can never hold NaN.

**H2. Gain staging: Phaser and Flanger add up to +15 dB at full mix.**
- The phaser feedback loop wraps an all-pass chain whose DC gain is 1, so its DC gain is
  `1/(1-0.82)` = 5.6 (+15 dB) for Phaser High (`effects.rs:30`, `:1300`).
- The flanger returns `dry + wet` as its *wet* signal (`effects.rs:867`), with fixed
  feedback 0.72 and no limiting. At DC and at every comb peak that is `1 + 1/(1-0.72)` =
  4.57 (+13 dB). The mix crossfade then adds dry again at intermediate settings.

*Evidence:* probes `phaser_feedback_does_not_boost_low_frequencies_beyond_6_db` (measures
5.56) and `flanger_full_mix_does_not_boost_beyond_6_db` (measures 4.57).
*Consequence:* selecting these effects makes the output limiter work hard (audible pumping),
and the delay-line write clamp at ±2 can hard-clip inside the flanger loop.
*Fix:* scale the loop input by `(1-fb)`, or normalise the wet output by the loop's peak
gain. Make the flanger's wet output just the delayed signal, so the mix control is the only
place dry is summed. See also D4: a phaser needs that dry sum to make notches at all.

### Medium

**M1. Clicks: enable, type change and the mix control are not smoothed.**
`set_enabled` (`effects.rs:430`) and a type change in `set_params` (`:398`) switch from dry
to the reset (silent) wet signal in one sample. `self.mix` (`:445`, used at `:477`) takes a
knob or MIDI change in one step; only the *modulation* offsets pass through the 5 ms
`EffectModulationSmoother`. `param1`/`param2` knob moves are also unsmoothed. That causes
zipper noise on Distortion drive, the HP cutoff, phaser depth and Reverb decay. Delay time
is the exception: it has its own crossfade.
*Evidence:* probes `enabling_an_effect_does_not_step_the_output` (0.5 → 0.07 in one
sample) and `mix_change_does_not_step_the_output` (0.5 → 0.04).
*Fix:* route the base `mix`, `param1` and `param2` through the existing smoother, so it
smooths `base + modulation` rather than only the modulation. Give enable and type changes a
short (about 10 ms) wet-gain ramp: fade out, switch or reset, fade in.

**M2. The sound changes with the DSP sample rate; the Daisy's default 24 kHz rate is
affected.**
The Daisy default features include `downsampling`, which runs the engine and effects at
half rate (`hardware/daisy/firmware/Cargo.toml:11`). The 32 kHz and 36 kHz variants change
it again. Several coefficients are per-sample constants rather than frequencies:

| Constant | Where |
| --- | --- |
| BBD tone `0.12` | `effects.rs:762` |
| Distortion tone `0.03..0.58` | `:1186` |
| Reverb damping `0.08..0.42` | `:1069` |
| Phaser all-pass coefficients `0.12..0.84` | `:901` |

At 24 kHz every one of these corners and notches drops an octave against desktop at 48 kHz.
*Evidence:* probe `distortion_tone_time_constant_does_not_depend_on_sample_rate`. The 63 %
rise takes 0.67 ms at 48 kHz and 1.33 ms at 24 kHz.
*Fix:* express each as a cutoff in Hz, and compute `1 - exp(-2π·fc/fs)` (or the bilinear
all-pass coefficient) when the parameter or the sample rate changes, not every sample.

**M3. Flanger depth past about 0.6 drives the swept delay below zero, so the sweep sticks
at one sample.**
`effects.rs:857`: the centre is 3 ms and the depth is 0.2–5.0 ms. At depth 1 the
sweep bottom is −2 ms. `DelayBuffer::read` clamps it to 1 sample, so about 30 % of each
cycle is flat at the minimum delay. That flat stretch makes an audible "stop" and a corner
in the sweep.
*Evidence:* probe `flanger_sweep_never_reaches_the_minimum_delay` (the bottom is −2 ms).
*Fix:* make the depth proportional to the centre, `centre·(1 + depth·sin)` with
depth < 1, or sweep between a minimum of about 0.1 ms and a maximum delay.

**M4. Effect-modulation depth depends on how many voices are sounding.** *(Code reading;
not probed.)*
`layer.rs:1266` sums `block.effect_modulation()` over *active* blocks only and divides by
the region's total `pack_count`. Each block's value is a `reduce_mean` over all lanes
(`voice/mod.rs:1638`). So a global LFO routed to FX Mix has full depth only when every
block is active. With fewer notes it is scaled down, and it jumps (smoothed over 5 ms) as
voices start and finish.
*Fix:* average over active blocks or lanes only. Better still, compute FX modulation once
per layer from layer-level sources: on the Rev2 the effect is per layer, not per voice.

**M5. The HP Filter recomputes `powf` every sample while modulated.**
`effects.rs:1213` caches the coefficient by `param1` bits. With any FX Param 1 modulation
the smoother changes those bits every sample.
*Evidence (host timing):* HP Filter costs 8.2 ns/sample static and 65 ns/sample modulated,
an 8× increase, making it the most expensive effect on desktop. On the Daisy, which
uses the cheaper `exp2` path, it is 2.5× (172 → 424 cycles per DSP sample).
*Fix:* update coefficients at control rate (the engine already has a control clock), or
use the `exp2` path everywhere.

### Low

- **L1. Chorus pitch depth is extreme.** `effects.rs:802`: 13 ms depth at 7.55 Hz gives a
  peak delay slope of 2π·7.55·0.013 ≈ 0.62. That is a pitch swing of about +8/−17
  semitones, which sounds like a vibrato or warble, not a chorus. Cap the product of rate
  and depth, for example by scaling depth down as rate rises.
- **L2. Clock sync silently changes the division.** `effects.rs:1379` halves any time over
  1 s. At 30 BPM a 4-beat setting becomes ½ beat, and dotted or triplet values change
  meaning. The cap exists because memory holds about 1 s. Either document it, or clamp to
  the longest division that fits.
- **L3. LFO on delay time is stepped, not swept.** `retarget` (`effects.rs:618`) ignores
  changes under 8 samples and otherwise crossfades in 35 ms steps. Slow modulation
  therefore jumps between taps with no tape-style pitch bend, and small modulation is
  inaudible. That may be intended, but the docs should say so. For a BBD-style effect a
  smoothed, read-interpolated delay time is the expected behaviour.
- **L4. The reverb "all-pass" is not all-pass.** `effects.rs:1405` uses the Freeverb form
  (`y = d - x`, write `x + 0.5d`). Its magnitude ripples between 1.0 and 1.67 (±4.4 dB
  comb colouration). It is the well-known Freeverb choice, so this is fidelity, not a bug.
- **L5. Ring Mod tracking.** `effects.rs:1159`: `note_hz × 4.25` can exceed Nyquist on high
  notes, especially at 24 kHz on the Daisy. A sine carrier only folds, but the folded
  frequency is musically wrong. Clamp it to about 0.45·fs.
- **L6. Distortion aliases.** `effects.rs:1185`: `tanh` with up to ×41 drive at base
  rate, and on the Daisy at 24 kHz. No oversampling and no ADAA (anti-derivative
  anti-aliasing). Not measured with an FFT; at that drive the harmonics are strong, so
  folding is certain. First-order ADAA of `ln cosh` is cheap. Alternatively, 2×
  oversampling with the existing `upsampler` could apply to this stage only.
- **L7. `HighPass` "resonance" is a plain output gain.** `effects.rs:1221`
  (`1 + 0.75·param2`). There is no resonance. Rename it, or make it a real two-pole
  (state-variable filter) high-pass with Q.
- **L8. Daisy effects memory is twice what the DSP rate needs.**
  `firmware/src/main.rs:22` sizes the memory from the 48 kHz USB rate. The effects run at
  24 kHz, so 384 KB of SDRAM holds 2 s per side while `delay_seconds` caps at 1 s. That is
  harmless, but the right size is `internal_sample_rate × 2 × LAYERS`.

## Design

**D1. `noctum-core` contains the Rev2's effects list.** `EffectType` (`effects.rs:38`) is,
item for item, the Rev2's effect menu, including names such as "DDL Stereo", "Phaser Mst"
and "Flanger 1/2". It also holds Rev2-flavoured fixed constants (`PHASER_*_FEEDBACK`,
`FLANGER_*`). It does not literally name an instrument, but it is an instrument's panel in
the generic crate. A second instrument (say a Prophet-08, which has no effects, or another
synth with different effects) cannot pick a subset or re-tune one without forking the enum.
*Recommendation:* keep generic building blocks in `noctum-core::dsp`:

- `ModulatedDelay` (fractional read, optional feedback, tone)
- `AllpassChain`
- `SchroederReverb`
- `Waveshaper`
- `OnePole`

Each takes `fs` and parameters in physical units (Hz, ms, gain). Move `EffectType`, the
0..1 parameter curves (ms ranges, rate ranges, feedback constants) and the
`EffectsState` selector into `noctum-hesper::rev2::effects`.

**D2. `EffectParams` is a lowest-common-denominator.** `param1`/`param2` mean something
different for every type, and the per-type mapping lives as magic numbers inside each
`next()`. The 0..1 curves are instrument policy, the DSP is generic, and right now they are
fused. Splitting them (D1) also fixes M2: the curves produce Hz/ms, and the DSP converts
them with `fs`.

**D3. The control-rate versus audio-rate split is missing.** Each sample recomputes the
following, even though modulation arrives at control rate (`layer.effect_modulation()` is
captured per control update):

- `ProcessContext`
- `delay_seconds` (for clock sync, an array index plus a division by tempo)
- `retarget`
- phaser coefficients
- `powf` (M5)

Add a `prepare(control)` step on the control tick that computes physical coefficients. The
smoother then interpolates *coefficients* (or the delay time) per sample. This roughly
halves several effects' cost and makes M1 and M5 fall out.

**D4. Wet/dry semantics differ per algorithm.** Flanger returns `dry + wet`, the other
effects return wet only, and the phaser therefore has no notches at mix = 1 (the all-pass
chain alone only shifts phase). Make every algorithm return wet only. Phaser and flanger
then reach their intended notches at mix 0.5, and the documented "mix 1 = wet only"
(`param_spec.rs:566`) holds.

**D5. Per-effect stored params with a single "selected" view is surprising.**
`set_type` alone (`effects.rs:437`) brings back whatever params that algorithm last had,
and `params()` reports them. The Rev2 patch stores a single param1/param2, and the engine
always calls `set_params` with all fields, so it works, but the 13 copies of `RuntimeParams`
are dead weight. Store one `RuntimeParams` in `EffectsState`.

**D6. Memory and validity tracking.** Not clearing the delay memory, plus `written`
tracking, is a good real-time choice. However:

- Every read pays a `written == len` branch, `% len` (an integer divide) and a
  float→usize floor (`effects.rs:1260`).
- A power-of-two segment length with a mask would remove the divide. On the Daisy,
  SDRAM at 24 kHz has ample room for padding.
- The reverb has already been hand-optimised (`PreparedDelay`). The general
  `DelayBuffer` has not, which is why the plain delays cost more than the reverb on desktop
  (below).

## Performance

Host timing, release build, M1 Max, 2 M samples per effect, mix 0.5. These are ns per
stereo sample for one layer; the "modulated" column adds an FX Param 1 ramp.

| Effect | Static | Modulated |
| --- | --- | --- |
| Delay Mono | 25.5 | 24.4 |
| DDL Stereo | 58.4 | 54.5 |
| Bucket Brigade Delay | 56.3 | 57.7 |
| Chorus | 33.2 | 33.5 |
| Phaser High | 27.4 | 28.1 |
| Flanger 1 | 37.2 | 37.9 |
| Reverb | 48.4 | 49.4 |
| Ring Mod | 16.5 | 17.8 |
| Distortion | 31.7 | 32.3 |
| HP Filter | **8.2** | **65.1** |

Observations:

- The plain stereo delays cost more than the 14-line reverb. Each sample makes four
  interpolated `DelayBuffer::read` calls, each with two `% len` and two validity branches,
  plus two `tanh`. Hoisting the crossfade (read both taps only while `fade < 1`) halves the
  reads in the steady state. Masking (D6) removes the divides.
- HP Filter's 8× jump under modulation is M5.

### Daisy (Micro 4)

Production build: `NOCTUM_BENCH_ONLY=effects make -C hardware/daisy bench-dsp-micro-4`,
with the default divisor 8, the DSP at 24 kHz and caches on. This was one run, and
averages move by about 3–5 % between equivalent images. Each cost is the case's
`raw_avg` minus the `fx-sweep-off` baseline (four saw notes, 77,985 cycles/block).
A block is 16 DSP samples, and the budget is 320,000 cycles. The raw log is kept
locally in `bench/2026-12-10-effects/`, which is gitignored.

| Case | Cycles/block | Cycles/DSP sample | % of budget |
| --- | ---: | ---: | ---: |
| Reverb | 32,207 | 2,013 | 10.1 |
| DDL Stereo | 21,029 | 1,314 | 6.6 |
| DDL Stereo, LFO on Param 1 | 22,015 | 1,376 | 6.9 |
| Bucket Brigade Delay | 20,614 | 1,288 | 6.4 |
| Chorus | 15,521 | 970 | 4.9 |
| Chorus, LFO on Param 1 | 16,250 | 1,016 | 5.1 |
| Flanger 1 / 2 | 15,147 / 15,242 | about 950 | 4.7 |
| Delay Mono | 12,901 | 806 | 4.0 |
| Phaser High / Low / Mst | about 9,420 | 589 | 2.9 |
| Ring Mod | 5,886 | 368 | 1.8 |
| Distortion | 4,914 | 307 | 1.5 |
| HP Filter | 2,755 | 172 | 0.9 |
| HP Filter, LFO on Param 1 | 6,779 | 424 | 2.1 |

What this shows:

- **The Daisy ranking differs from desktop.** Reverb is the most expensive effect,
  at about 10 % of the block budget: 2,000 cycles for 14 delay reads and writes per
  sample. That points at SDRAM access, not arithmetic. The plain stereo delays are
  next, at about 6.5 %.
- **The effects fit the budget comfortably.** The worst case (reverb) leaves 208,000
  cycles of headroom with four voices. Effects cost is real but not the bottleneck;
  voices are.
- **M5 is smaller on the Daisy.** The `exp2` path makes modulated HP Filter 2.5× its
  static cost (+4,000 cycles, 1.3 % of budget), not 8× as on desktop. It is still
  worth moving to control rate.
- **Ring Mod costs 368 cycles/sample for one sine carrier.** `F32::sin` of
  `TAU·phase` is the cost; a quadrature oscillator (a rotating complex phasor) would
  be a few multiplies.
- **Prioritise optimisation by cost.** Reverb (keep its read and write addresses in
  SRAM or D-cache-friendly blocks, or move the shorter all-pass lines to internal
  RAM), then the delay `% len` reads (D6).

`bench-dsp.rs` gained the `NOCTUM_BENCH_ONLY=effects` sweep used here. It is documented
in `hardware/daisy/firmware/PERFORMANCE.md`.

## Prioritised fix list

1. **H1:** NaN guard at the effect input, and a NaN-safe write clamp. Tiny change,
   removes a permanent failure mode.
2. **M1:** smooth base mix, param1 and param2 through the existing smoother; ramp enable
   and type changes.
3. **H2 + D4:** wet-only outputs; normalise phaser and flanger feedback gain.
4. **M2 + D3:** move parameter→coefficient mapping to control rate in physical units.
   This fixes the 24 kHz Daisy mismatch and M5.
5. **M3, M4:** fix the flanger sweep range and the FX-modulation averaging.
6. **D1/D2:** move `EffectType`, the curves and the selector into `noctum-hesper`; keep the
   generic delay, all-pass, reverb and waveshaper blocks in `noctum-core::dsp`.
7. Reverb memory layout on the Daisy (10 % of the block budget), then the delay reads.
8. Low items as they come up. L6 (distortion ADAA) is worth doing during step 4.

When fixing each item, remove `#[ignore]` from its probe so the probe becomes a
regression test.

## Reverb algorithms

`noctum-core::dsp::effects` holds six reverbs. The Rev2's Reverb type runs the
Schroeder by default, unchanged; `ControlMessage::SetReverbAlgorithm` (the desktop
settings) picks another.

Daisy cycles per DSP sample for one layer's effect section
(`NOCTUM_BENCH_ONLY=effects-alone`, `reverb-all`, instruction and data caches on,
delay memory in SDRAM; the budget is 20,000 on Micro 4 and 10,000 on Micro 1):

| Reverb | Micro 4 (24 kHz) | Micro 1 (48 kHz) |
|---|---|---|
| Effect disabled | 54 | 54 |
| FDN 4 | 704 | 795 |
| Spring | 1,059 | 1,094 |
| Plate | 1,287 | 1,378 |
| FDN 8 | 1,299 | 1,376 |
| Schroeder | 1,373 | 1,375 |
| Hall | 1,573 | 1,663 |
| FDN 16 | 2,590 | 2,661 |
| Convolution, 0.3 s response | 7,984 | 15,140 |

The convolution does not suit the Daisy. On Micro 4 it costs 15,058 cycles with a
0.65 s response, 29,381 with 1.3 s and 44,060 with 2 s, and its worst 16-sample
block at 0.3 s took 179,894 of 320,000 cycles.

With the original harness and the firmware's features (no `reverb-*`), the other
effects measure within about 1 % of the previous commit and the Schroeder 3 % higher
(1,349 against 1,309), which is inside the layout noise `PERFORMANCE.md` describes.

All the reverbs together do not fit the firmware: the image exceeds the 480 KB
`BOOT_SRAM` window by about 2 KB. Each is therefore behind a `reverb-*` feature, off
in the firmware. Each model's feature set in `hardware/daisy/Makefile` then picks one:
FDN 8, or FDN 4 on Micro 6 (see `docs/dev/src/platforms/daisy.md`).
