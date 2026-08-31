# Plan 13 — nonlinear-phase BLEP and LP-BLIT closeout

## Disposition

- **Retain `nonlinear-phase-blep-v1` in the isolated research registry.** The
  Butterworth-5 and elliptic-5 causal BLEP bases are bounded, deterministic,
  compact, and materially reduce the conservative 8× implementation residual
  for saw and pulse. This is an analysis/audition result, not production
  promotion: no listening preference or named-target advantage was established.
- **Reject LP-BLIT for later integrated models.** Keep `lp-blit-v1` registered
  only so the result remains reproducible. Its corrected residual loses to
  PolyBLEP at upper pitches, its lowpass character is closely bracketed by a
  filtered-PolyBLEP control, and its cost/state/latency are disproportionate.
- Keep the accepted production table BLEP/PolyBLEP paths, `SawMethod`, live
  engine dropdown, and firmware selection unchanged.

Scripts: [`../scripts/nonlinear_phase_basis.py`](../scripts/nonlinear_phase_basis.py),
[`../scripts/lp_blit.py`](../scripts/lp_blit.py), and
[`../scripts/compare_plan13.py`](../scripts/compare_plan13.py). Machine-readable
cases: [`nonlinear-phase-lp-blit-v1.json`](nonlinear-phase-lp-blit-v1.json).

## What was implemented

The nonlinear-phase branch follows Pekonen and Holters: Butterworth-5 and
elliptic-5 analog prototypes are decomposed into one real and two conjugate
recursive sections. Arbitrary fractional edge offsets excite those fixed
sections with a two-sample maximum burst. Overlapping corrections add into the
same LTI bank. The Rust table is a deterministic 80-byte output of
`nonlinear_phase_basis.py --mode emit-rust`; regeneration matches byte-for-byte.
The Rust adapter supports saw, pulse, pulse-width changes, pitch changes, note
reset, and prototype selection. Python also retains the BLAMP formulation and
triangle comparison; the Rust triangle port was intentionally omitted because
the existing sparse production PolyBLAMP is already strong and Plan 13 forbids
replacing it without a promotion result.

The LP-BLIT branch implements the Hammerich pulse, sample-rate alias constraint,
saw/pulse/triangle impulse trains, analytic unit-area normalization, and the
second-order zero-DC leaky integrator. Every active pulse stores immutable
kernel parameters. Rendering is bounded to 192 pulses; extreme-control tail
support is shortened from the actual edge rate so the fixed pool cannot
saturate. Normalization is O(1), not a frequency-dependent loop per output sample. Pitch or kernel-parameter
changes flush pending pulse tails while preserving integrator state. Pulse
width changes schedule a correctly signed boundary event. LP-BLIT deliberately
does not advertise hard sync or audio-rate PWM.

Both adapters reject unsupported waveform/event combinations with typed errors
instead of falling through to a different waveform or panicking. Neither is in
production voice or firmware dispatch.

## Adversarial metric correction

The provisional report counted energy outside coherent harmonic bins and called
it alias energy. That is invalid for periodic oscillators: aliased harmonics fold
onto other harmonic bins, so an exactly periodic but badly aliased waveform can
score near numerical silence. The provisional LP-BLIT result of −85 to −129 dB
was therefore withdrawn.

Revision 2 uses a conservative **oversampled implementation residual**. Each
base-rate method is rendered again at 8× with the same physical bandwidth and
latency, brickwall-filtered at the base Nyquist frequency, and decimated. RMS
and worst-component differences include aliasing plus rate-dependent numerical
error, so they are an upper bound rather than a pure alias decomposition. The
report still records the old quantity as `periodic_leakage_db`, explicitly not
as alias evidence. Arbitrary oscillator phase and linear delay are removed
before relative harmonic-phase scoring. Unsupported BLEP/BLAMP combinations
are recorded as errors rather than silently rendered with the wrong basis.

## Static spectral result

48 kHz, 64 coherent periods, 110/220/440/880 Hz; values are ranges over pitch:

| Saw method | 8× residual dB | aligned shape NRMSE | relative harmonic phase |
| --- | ---: | ---: | ---: |
| PolyBLEP | −29.5…−20.3 | 0.034…0.094 | ~0° |
| filtered PolyBLEP (4-pole, 16 harmonics) | −53.0…−17.6 | 0.146…0.163 | 36.8…81.7° |
| compact linear-phase table reference | −23.4…−14.3 | 0.028…0.079 | 0.63…0.66° |
| NLP Butterworth-5 BLEP | −48.6…−39.8 | 0.025…0.070 | 18.9…19.4° |
| **NLP elliptic-5 BLEP** | **−69.6…−61.1** | 0.040…0.113 | 30.6…31.8° |
| LP-BLIT (16, 0.8) | −34.9…−15.6 | 0.126…0.213 | 89.2…91.8° |

Pulse shows the same separation: elliptic BLEP is −71.1…−64.2 dB versus
PolyBLEP at −31.3…−22.0 dB, with aligned NRMSE 0.033…0.094. The Python
elliptic BLAMP triangle reference reaches −117.4…−94.1 dB and NRMSE below
0.009; it remains an offline ceiling because the production PolyBLAMP already
scores −69.7…−42.5 dB with NRMSE below 0.008.

LP-BLIT improves on PolyBLEP at 110/220 Hz but is already worse by 440 Hz and
about 4.8 dB worse at 880 Hz saw. Its filtered shape is not uniquely valuable:
the four-pole PolyBLEP control spans comparable legal-harmonic attenuation and
equal or lower aligned error in most saw cases. This, rather than the invalid
periodic-leakage number, triggers the LP-BLIT stop rule.

The compact linear/minimum-phase table entries are analytic references from the
Python evaluator, not claims about the exact production table implementation.
Production PolyBLEP is mirrored explicitly by the Python corner law; Rust
registry timing uses the actual production adapters.

## Transitions, boundedness, and cost

Rust integration tests cover deterministic renders, all declared waveforms,
44.1/48/96 kHz pitch stability, pulse-width and 110→1760 Hz transitions,
parameter persistence/range checks, bounded finite output, unsupported hard
sync, and unsupported Saw/Triangle blend. The transition stress alternates
pulse width during the post-jump window and holds peak/adjacent step below 4.0.
This is a numerical safety gate, not a substitute for a listening click gate.

Five release CLI runs on the development host at 48 kHz/880 Hz, 8,192 warmup
and 262,144 measured saw samples produced these medians:

| Registry model | ns/processed sample | mutable bytes | immutable bytes | reported max latency |
| --- | ---: | ---: | ---: | ---: |
| Table BLEP | 35.86 | 352 | 0 | 0 |
| PolyBLEP | 31.80 | 352 | 0 | 0 |
| **NLP BLEP** | **12.10** | **144** | **80** | **0** |
| LP-BLIT | 135.93 | 4,712 | 0 | 4,096 samples |

These are scalar registry timings including configure, warmup, render, hashing,
and signal metrics; they are useful for relative desktop cost but are not a
full-voice or embedded benchmark. NLP's expensive transcendental excitation is
event-local, so its average scalar result is favorable. LP-BLIT is about 4.3×
the PolyBLEP registry cost and 13.4× its mutable state. Its causal delay depends
on pitch and parameters; the descriptor reports the enforced worst-case bound.

The feature compiles in a no-default-feature, `wide-1`, gain-limited/pass-through
configuration, confirming the `no_std` contract. No hardware timing is claimed:
Plan 13 remains excluded from firmware dispatch, so flashing it merely to quote
a cycle count would violate the isolation decision. A hardware benchmark is a
future promotion requirement for NLP, not evidence needed to reject LP-BLIT.

## UI and promotion boundary

Both IDs and parameter descriptors appear in `analog_osc_research --list`, and
the renderer writes WAV/JSON artifacts for desktop audition. No Params or live
Oscillator Lab engine option was added. NLP has not passed a blind listening
gate, and LP-BLIT is rejected; registry visibility preserves research access
without implying either is a supported playable engine.

## Reproduction

```bash
python3 plans/analog-osc/research/scripts/test_nonlinear_phase_basis.py
python3 plans/analog-osc/research/scripts/test_lp_blit.py
python3 plans/analog-osc/research/scripts/test_compare_plan13.py
python3 plans/analog-osc/research/scripts/compare_plan13.py \
  --output plans/analog-osc/research/reports/nonlinear-phase-lp-blit-v1.json

RUST_MIN_STACK=16777216 cargo test -p synth-core \
  --features oscillator-research --test analog_osc_research
cargo check -p synth-core --no-default-features \
  --features oscillator-research,wide-1,filter-gain-limited,filter-pass-through
cargo run --release -p synth-tools --bin analog_osc_research -- --list
cargo run --release -p synth-tools --bin analog_osc_research -- \
  --model nonlinear-phase-blep-v1 --waveform saw --frequency 880 \
  --warmup 8192 --samples 262144 --param prototype=1
```
