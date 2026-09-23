# Pro-2 Target Characterisation

**Order:** 18 · **Depends on:** plans 06–08 · **State:** `[~]` software phases
0–2 complete; live smoke and capture phases 3–4 pending hardware.

**Progress:**

- Phase 0 complete (2026-08-31). Protocol registry (`resolve_protocol`,
  `resolve_extractor`), capability validation at project creation, NRPN
  transport (`synth-capture/src/targets/nrpn.rs`), and additive domain
  extensions (`LfoId`, fine-tune, slop, drive, LFO-rate settings;
  `lfo_count`/`supports_slop`/`supports_drive` capabilities) are implemented and
  covered by simulated tests. Known adapter guidance: batch NRPN writes and
  end the batch with `send_nrpn_reset` so the synth does not leave a
  parameter selected.
- Phase 1 complete (2026-08-31), except the live hardware smoke. `pro2-v1`
  adapter implemented (`synth-capture/src/targets/pro2_v1.rs`): fingerprinted NRPN
  mapping (fingerprinted), documented `reset()` state, osc-1 capture with
  shape-mod pulse width, seven operator steps, and a SysEx device-inquiry
  identity probe (family 0x2C, OS version) that fails loudly without a MIDI
  input port. Enabling work: `capture_oscillator` protocol config with
  serde-default `Two` (legacy projects unchanged), `preferred_capture_oscillator`
  and `recommended_settle` capabilities (Pro-2 settle raised to 0.75 s for
  the ~45-message NRPN reset), MIDI input transport
  (`synth-capture/src/midi/midir_input.rs`) and `--midi-input-port`,
  identity probe wired into `doctor` with the result recorded in
  `DoctorRecord.identity`, and `Box<dyn SynthTarget>` CLI dispatch. Open
  hardware items: verify Filter-1 boost neutral position and the shape-mod
  50% duty mapping during the live smoke.
- Phase 2 software complete (2026-09-01), except the live protocol smokes. All
  eleven new case builders resolve through the shared registry, every Pro-2
  case is checked against the adapter in tests, and `run --dry-run` validates
  all case operations without requiring a hardware doctor record. The shared
  protocol-suite extractor writes versioned JSON with project/target/protocol
  provenance and WAV checksums. VCA release cases use an explicit post-note-off
  recording segment. Pro-2 adapter revision 2 also zeros Filter-1 envelope
  velocity, delay, and repeat.
- Measurement boundary made explicit: the present mono recorder and independent
  internal-noise takes can estimate filter magnitude but not coherent phase.
  `filter-frf-v1` therefore emits magnitude response and an explicit null phase
  with the limitation recorded. `chain-loopback-v1` is a chain-health/onset
  check until a generated electrical stimulus and simultaneous reference
  channel are added; it does not claim a calibrated transfer function.

## Decision context

A Sequential (Dave Smith Instruments) Pro-2 is available for a limited
window. The Pro-2 is not a Prophet Rev2 and is not a Prophet-5: it is a
mono/paraphonic hybrid with four DSP-based oscillators, a digital
pre-filter Character section, and a dual **analog** filter bank. It becomes
its own named target profile `pro2-v1`. Its data is never merged with the
Arturia Prophet-5 V software profile or any future Rev2 hardware profile.

The characterisation serves three goals:

1. **Oscillator character.** Capture the classic waveforms of a Pro-2
   oscillator, and measure its per-oscillator Slop implementation on a
   digitally stable source. This is clean evidence about how a shipped
   Sequential instrument layers drift on top of stable oscillators.
2. **Control laws and filters.** Measure pitch, cutoff, and resonance
   control laws and the analog filter responses. Filter 1 is a 4-pole
   resonant low-pass explicitly inspired by the original Prophet-5 filter,
   the same lineage as the Rev2 filter; this data informs the production
   filter implementation even though the unit is not a Rev2.
3. **Entry evidence for plans 14 and 15.** Level sweeps through the Drive
   character stage test whether measurable level-dependent harmonic change
   exists (plan 14's entry gate). Long-form held notes at several Slop
   amounts produce the drift statistics plan 15 consumes.

## Instrument facts relevant to capture

Verified against the Pro-2 Operation Manual v1.2 and the OS v1.4 addendum
(see References). Key facts:

- Four DSP oscillators plus a sine sub oscillator. Osc shape is one
  parameter per oscillator with values 0–32: 0 off, 1 saw, 2 super saw,
  3 pulse, 4 triangle, 5 sine, 6–17 complex shapes, 18–29 superwaves,
  30–32 noise colors. Osc 4's shape range is limited to 0–19. Shape Mod is
  the pulse-width control when shape is pulse.
- Per-oscillator Slop, glide, sync, key follow, and wave reset. FM/AM
  cross-modulation between oscillators.
- Character section (digital, pre-filter): Air, Girth, Hack, Decimate,
  Drive.
- Dual analog filters: Filter 1 4-pole low-pass with resonance, key
  amount, and boost; Filter 2 2-pole state-variable with continuous
  low-pass/notch/high-pass mode plus optional band-pass. Serial-to-parallel
  routing, oscillator split, tuned feedback.
- Five loopable Delay+ADSR envelopes, four LFOs, 16-slot modulation
  matrix, mono/paraphonic key modes.
- MIDI: NRPN is the preferred parameter transport and is fully documented.
  Program parameters are NRPN 0–1023, globals 1024–1045, using standard
  CC 99/98 parameter selection and CC 6/38 value entry with 14-bit values.
  A 7-bit CC fallback table exists. SysEx device inquiry (DSI ID 0x01,
  family 0x2C) reports the OS version. All Notes Off (CC 123) is
  documented. Program change with bank select addresses 99 programs per
  bank across four user and four factory banks.

Selected program NRPNs used by this plan (full table in the manual):

| NRPN | Parameter | Range |
| ---: | --- | --- |
| 0/18/36/54 | Osc 1–4 Pitch | 0–120 |
| 1/19/37/55 | Osc 1–4 Fine Tune | 0–100 |
| 2/20/38/56 | Osc 1–4 Level | 0–127 |
| 3/21/39/57 | Osc 1–4 Shape | 0–32 (osc 4: 0–19) |
| 4/22/40/58 | Osc 1–4 Shape Mod (pulse width) | 0–127 |
| 9/27/45/63 | Osc 1–4 Slop | 0–127 |
| 11/29/47/65 | Osc 1–4 Sync | 0–1 |
| 72 | Sub Osc Level | 0–127 |
| 80–84 | Air, Girth, Hack, Decimate, Drive | 0–127 |
| 90 | Filter 1 Frequency | 0–164 |
| 91/92/93 | Filter 1 Resonance / Key Amount / Boost | 0–127 |
| 94–96 | Filter 2 Frequency / Resonance / Key Amount | 0–127 |
| 97 | Filter 2 Mode | 0 LP, 63 notch, 127 HP |
| 98 | Filter 2 Normal to Band-Pass | 0–127 |
| 99 | Filter Selection | 0 F1, 1 F2, 2 both, 3 split |
| 100 | Filter Routing serial to parallel | 0–127 |
| 105/106 | Feedback Amount (signed) / Tuning | 0–254 / 0–48 |
| 107/109 | Voice Volume / Distortion Amount | 0–127 |
| 111–118 | VCA Env Amt, Vel→Amt, Delay, A, D, S, R, Repeat | — |
| 122–129 | Filter 1 Env Amt (signed) … Release, Repeat | — |
| 133–140 | Filter 2 envelope | — |
| 166–204 | LFO 1–4 Freq, Sync, Shape, Amount, Slew, Phase | — |
| 318 | Key Mode | 0 low, 1 high, 2 last, 3 paraphonic |

Selected globals: 1024/1025 master coarse/fine tune, 1026 MIDI channel,
1029 MIDI Param Send, 1030 MIDI Param Receive (0 NRPN, 1 CC, 2 Off),
1031 MIDI Control Enable, 1032 SysEx Enable, 1036 mono/stereo output.

Hazards that the adapter and runbook must control:

- OS 1.4 adds alternate tunings. Pitch-law capture is invalid unless the
  tuning table is 12-tone equal temperament. Verify at session start.
- Master coarse/fine tune must be centered before pitch-law capture.
- MIDI Param Receive must be NRPN or All before any automated parameter
  work; if it is set to CC or Off, NRPN writes are ignored.
- The front-panel master volume, interface gain, and cabling are fixed for
  the whole profile; any change requires a new loopback and new project
  fingerprints.

## Programme rules applied

- `pro2-v1` is a separate named profile (master plan rule 7). Nothing here
  is evidence about Prophet Rev2 hardware or the Arturia software profile.
- NRPN first, CC fallback only where NRPN is unavailable, operator steps
  only for what MIDI cannot reach (plan 08 parameter-transport rule).
- Baseline immutability: this plan touches no production oscillator,
  filter, patch schema, or firmware code. All outputs are research
  artifacts under `synth-capture` and `plans/analog-osc/research/`.
- Reproducibility: every project records target descriptor, adapter
  revision, mapping fingerprint, protocol revision, sample rate, and WAV
  checksums.

## Phase 0 — registry and transport preparation (no hardware)

1. **Generalize the protocol registry.** `synth-capture` project creation
   currently hardcodes `oscillator-static-v1`. Replace the single-protocol
   check with a registry keyed by protocol ID so new protocols and their
   extractors register without touching project logic.
2. **NRPN transport.** Add a tested helper for 14-bit NRPN parameter
   selection and value entry (CC 99/98 then CC 6/38), plus data
   increment/decrement and RPN/NRPN reset. Keep it transport-agnostic so
   simulated tests can record message streams.
3. **Domain extensions.** Extend `ParameterSetting` and
   `TargetCapabilities` additively as each protocol requires (filter
   frequency/resonance sweeps, envelope grids, LFO rate, slop amount,
   drive/level settings). Serialized forms stay stable and versioned.

**Acceptance:** existing Arturia and fake-target behavior is unchanged;
registry, NRPN helper, and domain additions are covered by simulated
tests; workspace gates pass.

## Phase 1 — `pro2-v1` target adapter

Implement `synth-capture/src/targets/pro2_v1.rs` following the
`prophet5_v1` adapter shape:

- **Mapping table and fingerprint.** Semantic name → NRPN number, range,
  and capture-neutral value for every parameter the protocols use. The
  fingerprint covers the mapping exactly as for `prophet5-v1`.
- **Descriptor.** Target ID `pro2-v1`, target revision, adapter revision,
  mapping fingerprint.
- **Capabilities.** One capture oscillator (osc 1), waveforms saw,
  triangle, pulse, MIDI note range per the keyboard (verify against the
  unit's actual range), silence supported.
- **Audio requirements.** 96 kHz float32 capture, consistent with plan 07.
- **Settle policy.** Parameter and reset settle durations appropriate for
  the analog filter path; tuned by smoke test and recorded.
- **`reset()`.** Fully automated via NRPN to a documented capture state:
  osc 1 at nominal level with per-case shape; osc 2–4 levels zero; sub
  level zero; all slop zero; glide off; sync off; Character Air/Girth/
  Hack/Decimate/Drive zero; feedback amount zero (127 in the signed
  encoding); distortion zero; delays zeroed; arpeggiator and sequencer
  off; key mode last-note; Filter Selection = Filter 1 only; Filter 1
  frequency maximum, resonance zero, key amount zero, boost at its
  verified neutral position; VCA envelope instant attack, zero delay,
  full sustain, short release, velocity sensitivity off; Filter 1
  envelope amount centered (zero modulation); voice volume at the
  documented fixed value.
- **`panic()` / `prepare_session()`.** All Notes Off plus damper release;
  panic before every take batch.
- **Operator setup steps.** MIDI Param Receive = NRPN or All; fixed MIDI
  channel; master coarse/fine tune centered; tuning table = 12-TET;
  pitch wheel centered and mod wheel zero; front-panel master volume at
  the documented position; audio cabling and interface gain fixed;
  warm-up of at least 20 minutes before the first take.
- **Doctor probe.** SysEx device inquiry: confirm family 0x2C, record OS
  version in project metadata, and fail loudly if the unit does not
  identify as a Pro-2.
- **Tests.** Unit tests against a recording MIDI transport covering
  reset state emission, NRPN encoding, waveform selection, unsupported
  parameter rejection, panic, and operator-step ordering, mirroring the
  `prophet5_v1` test suite.

**Capture source decision:** osc 1 is the capture oscillator. All four
oscillators are the same DSP family, and osc 1 exposes the full shape
range. A small three-pitch spot check of osc 2 against osc 1 is included
in stage 1 to measure per-unit oscillator variation; it is diagnostic,
not part of the static bank.

**Acceptance:** simulated tests green, `doctor` passes against the
simulated transport, and a live smoke on the unit confirms reset state,
note capture, and panic.

## Phase 2 — protocol suite

Each protocol gets a case builder, validation thresholds, an extractor,
simulated tests, and `--dry-run` support, following plan 08's catalog
contracts. Order is session priority.

| Protocol | Measures | Extractor outputs |
| --- | --- | --- |
| `chain-loopback-v1` | Chain noise/spectral health and onset latency | Noise floor, spectral landmarks, latency |
| `control-law-pitch-v1` | MIDI note + fine tune → Hz/cents | Raw→Hz/cents tables, fit residuals |
| `control-law-cutoff-v1` | F1 frequency raw → Hz | Raw→Hz curve, method metadata |
| `control-law-resonance-v1` | F1 resonance → Q / self-osc onset | Raw→Q, onset threshold |
| `oscillator-pwm-static-v1` | Pulse width (Shape Mod) × pitch | Median cycles, duty metrics |
| `filter-frf-v1` | F1/F2 magnitude vs cutoff/resonance; F2 mode morph and band-pass using internal noise | Magnitude sets per condition; phase explicitly unavailable |
| `amp-env-shape-v1` | VCA envelope times/shapes | Time constants, shape summaries |
| `filter-env-shape-v1` | F1 envelope → cutoff motion | Env→cutoff timing/shape |
| `lfo-rate-law-v1` | LFO rate raw → Hz | Raw→Hz table |
| `drive-level-v1` (new catalog entry) | Harmonic ratios/time shape vs output level × Drive amount | Harmonic-ratio planes vs level and drive |
| `drift-longform-v1` (slop variants) | Slow drift, jitter, amplitude variation at slop 0/nominal/max | Period/amplitude/shape descriptor series and statistics |

Notes:

- `oscillator-static-v1` already exists and runs unchanged for saw,
  triangle, and 50% pulse. Complex shapes and superwaves are out of scope
  this round (see Out of scope).
- Cutoff-law method: self-oscillation where stable across the range,
  noise/impulse FRF elsewhere; the extractor records which method
  produced each point.
- `drive-level-v1` fixes pitch and waveform, sweeps output level at
  several Drive amounts, and extracts harmonic ratios with the same
  level-matching discipline as plan 03. Its purpose is plan 14's entry
  gate: repeatable level-dependent change that a linear path cannot
  explain.
- `drift-longform-v1` uses the plan 08 Tier B protocol with slop amount
  as an explicit case dimension (0, nominal, maximum). Multi-minute held
  notes per case.

**Acceptance (software complete 2026-09-01):** every protocol passes simulated
tests and `--dry-run`, extractors resolve for the complete registry, and
`validate_target` accepts the `pro2-v1` capability set. Live smoke gates remain
part of phase 3.

## Phase 3 — session runbook

Ship gates before the first take, per plan 08: simulated tests, dry-run,
and a live smoke on the Pro-2 for each protocol that will run that day.
Do not run a protocol whose gate is not green.

Sessions are staged because the protocol suite lands incrementally;
projects resume rather than restart.

**Stage 1 — oscillator evidence:**

1. Warm-up ≥ 20 minutes; confirm operator setup steps once.
2. `chain-loopback-v1`.
3. `oscillator-static-v1` (saw, triangle, pulse50).
4. Osc 2 spot check at three pitches.
5. `control-law-pitch-v1`.

**Stage 2 — filter evidence:**

6. `control-law-cutoff-v1`, then `control-law-resonance-v1`.
7. `filter-frf-v1` (Filter 1 first, then Filter 2 including mode morph).
8. `oscillator-pwm-static-v1`.

**Stage 3 — modulation and character evidence:**

9. `amp-env-shape-v1`, `filter-env-shape-v1`, `lfo-rate-law-v1`.
10. `drive-level-v1`.
11. `drift-longform-v1` at slop 0, nominal, and maximum (schedule last;
    it is the longest and least interruptible).

Operator discipline: absolute MIDI only; no cabling, gain, or sample
rate changes mid-profile without a new loopback and new fingerprints;
`status`/`verify` after each project; never conflate the Pro-2 profile
with any other dataset.

## Phase 4 — extraction, evidence, and reporting

- Derived artifacts land under the `pro2-v1` named profile with full
  provenance (target revision, adapter revision, mapping fingerprint,
  protocol revision, WAV checksums).
- Committed metadata: profile manifests and report JSON under
  `plans/analog-osc/research/profiles/` and `reports/`; recordings and
  regenerable binaries stay local per the root `.gitignore`.
- Report `research/reports/pro2-characterisation-v1.md` records control
  laws, filter FRF, envelope/LFO summaries, drive/level findings, drift
  statistics, and explicit limitations (single unit, one capture
  oscillator, digital character section).
- **No wavetable bank generation in this plan.** A bank is built only if
  the oscillator data later passes the same audit the Prophet-5 V r7
  capture passed, and that decision belongs to a follow-up.

## Follow-up consumers (later plans)

- **Plan 14 entry gate.** Evaluate with `drive-level-v1` results.
  Recorded caveat: the Pro-2 Character section is digital. Its Drive data
  shows whether level-dependent harmonic change is measurable and how it
  looks; it is not evidence about Rev2 analog output stages.
- **Plan 15.** Fit drift time constants and process structure from
  `drift-longform-v1` slop variants; the Pro-2's stable digital source
  separates the implemented slop layer from source instability cleanly.
- **Filter modeling.** Filter 1 control laws and FRF (Prophet-5-lineage
  4-pole) inform the production filter implementation and any later Rev2
  filter comparison.
- **Rev2 reuse.** When Rev2 hardware becomes available, the same protocol
  suite runs against a Rev2 adapter unchanged (plan 08 reuse rule).

## Out of scope

- Complex shapes, superwaves, and noise colors (later protocol with an
  extended shape vocabulary).
- A Prophet Rev2 adapter and Rev2 capture.
- Wavetable bank generation or any `synth-core` integration.
- Delay, feedback tuning, sequencer, arpeggiator, and modulation-matrix
  characterization beyond zeroing them for capture.
- Multi-unit variation claims from a single Pro-2.

## Completion criteria

- Registry generalization, NRPN transport, and `pro2-v1` adapter merged
  with simulated tests and a live smoke.
- All listed protocols pass their ship gates before use.
- Stage 1–3 sessions recorded with resume-safe projects and passing
  `verify`.
- `pro2-characterisation-v1.md` published with derived artifacts and
  limitations; plan 08 catalog and master plan updated with results.

## References

- Pro-2 Operation Manual v1.2 (MIDI implementation is Appendix D):
  <https://sequential.com/wp-content/uploads/2017/04/Pro-2-Operation-Manual-1.2.pdf>
- Pro-2 OS addenda 1.2–1.4 (alternate tunings, linear FM):
  <https://sequential.com/wp-content/uploads/2016/04/Pro-2-OS-1.2-Addendum.pdf>
  <https://sequential.com/wp-content/uploads/2017/04/Pro-2-Addendum-OS-v1.3.pdf>
  <https://sequential.com/wp-content/uploads/2018/10/Pro-2-Manual-Addendum-OS-v1.4.pdf>
- Product page: <https://sequential.com/product/pro-2/>
- Host capture programme: [`07-automated-synth-reference-capture.md`](07-automated-synth-reference-capture.md)
- Full-voice protocol catalog: [`08-full-voice-characterisation.md`](08-full-voice-characterisation.md)
- Capture tooling guide: [`synth-capture/docs/characterise-a-synth.md`](../../synth-capture/docs/characterise-a-synth.md)
- Existing target adapter template: `synth-capture/src/targets/prophet5_v1.rs`
- Plan 14 entry gate: [`14-antialiased-nonlinearity.md`](14-antialiased-nonlinearity.md)
- Plan 15 drift consumers: [`15-drift-variation-and-calibration.md`](15-drift-variation-and-calibration.md)
