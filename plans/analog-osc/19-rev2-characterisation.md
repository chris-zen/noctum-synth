# Prophet Rev2 Target Characterisation

**Order:** 19 · **Depends on:** plans 06–08 and 18 · **State:** `[~]` software
capture complete; scientific preflight and hardware sessions pending.

## Progress

- Target adapters `rev2-v1` and `rev2-emulation-v1` share one fingerprinted
  Rev2 NRPN map. The hardware profile requires the official device-inquiry
  family `0x2f`; the emulation profile intentionally skips identity while
  retaining distinct provenance.
- Shared target capabilities now describe filter topology, Filter 2 presence,
  Slop scope, level-nonlinearity support, and supported voice counts. Protocol
  construction can use those capabilities without target-ID conditionals.
- `filter-frf-v1` now emits the Rev2's 2- and 4-pole Filter 1 matrix without
  Pro-2 Filter 2 operations. `level-nonlinearity-v1` and
  `voice-variation-v1` are registered with versioned extractors.
- Adapter NRPNs are cross-tested against the same
  `synth_core::midi::rev2::ControllerDecoder` used by `synth-app`.
- `synth-capture compare` writes source-labeled JSON and Markdown deltas and
  rejects mismatched targets, mapping fingerprints, protocol revisions, or
  case matrices.
- A 96 kHz synth-app run completed all 535 cases under adapter revision 3 and
  passed project verification, but it did not pass the scientific preflight:
  triangle cases selected the Rev2 saw+triangle shape (raw 2) instead of
  triangle (raw 3). The revision-3 projects remain local diagnostic evidence
  and cannot be published as a passing preflight. Adapter revision 4 corrects
  the shape and the fingerprinted LFO-rate range. Rehearse the corrected
  matrix and inspect waveform identity before publishing a passing preflight.
- Adapter revision 4 passed a live 10-probe doctor and a bounded static-waveform
  diagnostic on 24 September 2026. Ten cases were committed and verified; at
  MIDI 43 and 56, the corrected triangle's second harmonic was approximately
  −101 dB and −117 dB relative to its fundamental, versus approximately
  −10 dB in both revision-3 captures. The diagnostic project is deliberately
  partial and does not satisfy the complete preflight gate.
- The full revision-4 synth-app run completed and verified **535/535** cases
  across 13 protocols; all doctors and extraction matrices pass. The
  [software-emulation audit](research/reports/rev2-synth-app-preflight-audit-v1.md)
  includes six plots and confirms the corrected saw/triangle/pulse identities,
  pitch, PWM, FRF pole coverage, envelope direction, program level, and Slop
  trend. Its scientific gate is **not passed**: LFO-rate aliasing, a false
  resonance onset, mixed-pitch voice statistics, low-cutoff spectral resolution,
  a missing oscillator-2 spot check, and incomplete executable provenance
  require correction. Do not promote the
  audit to `rev2-synth-app-preflight-v1` or enter hardware capture yet.
- Pending: repair/re-run the scientific preflight, live Rev2 identity smoke,
  staged hardware capture, and app-versus-hardware reports. No synthetic result
  is accepted as hardware evidence.

## Decision context

The production synth is Rev2-inspired and already implements the Rev2 MIDI
frontier. This makes `synth-app` unusually useful for rehearsing transport,
reset, case sequencing, extraction, and basic scientific sanity before using
hardware time. It is not an independent Rev2 reference: comparing code against
an emulation built from the same assumptions is circular for fidelity claims.

This plan therefore gives synth-app two explicit roles:

1. **Required preflight oracle.** Every Rev2-compatible capture protocol must
   complete through the real app and produce finite, interpretable metrics
   before the corresponding hardware session is allowed.
2. **Paired software baseline.** App and hardware summaries are aligned by
   protocol/case ID and published as descriptive deltas. The comparison has no
   fidelity pass threshold and cannot promote the emulation by itself.

Hardware recordings remain the only evidence about Prophet Rev2 behavior.
The hardware and app profiles are never merged.

## Instrument boundary

The plan supports both 8- and 16-voice keyboard or desktop Prophet Rev2 units.
Each hardware profile records model, installed voice count, serial, OS,
calibration state, tuning, MIDI path, audio interface, input gain, sample rate,
warm-up, and capture date. A different unit, voice expansion, calibration,
cabling, or gain state requires new provenance and project fingerprints.

Relevant capture facts from the official manual:

- Two DCOs per voice plus sub oscillator and noise; classic saw, triangle, and
  pulse are in scope. Saw+triangle is deferred.
- One resonant Curtis low-pass filter per voice, selectable between 2- and
  4-pole response.
- Osc Slop is a program-global control, unlike the Pro-2's per-oscillator Slop.
- NRPN is the preferred complete parameter transport. Device inquiry reports
  DSI/Sequential manufacturer `0x01` and Rev2 family `0x012f`.
- Programs have Layer A/B modes; capture uses normal mode with Layer A active,
  unison off, effects/arp/sequencer off, centered pan, and the left/mono output.

## Software architecture

### Named target profiles

| Target | Purpose | Identity |
| --- | --- | --- |
| `rev2-v1` | Prophet Rev2 hardware evidence | Mandatory universal device inquiry; family `0x2f` |
| `rev2-emulation-v1` | synth-app transport/extraction rehearsal | Explicitly skipped; never labeled hardware |

Both profiles emit identical program NRPNs and share the mapping fingerprint.
They differ in target/revision IDs, operator steps, and identity policy.

The reset establishes Layer A normal mode, osc 1 saw, osc 2 off, Slop zero,
open 4-pole filter, neutral filter/VCA envelopes, centered modulation amounts,
program volume fixed, no effects, no unison, and stopped arp/sequencer. It ends
with RPN/NRPN reset so no parameter remains selected.

### Target-aware protocol capabilities

The shared protocol seam represents:

- available filter topologies and whether Filter 2 exists;
- global versus per-oscillator Slop;
- availability of a level-nonlinearity sweep;
- supported polyphony counts.

Case tags add serde-defaulted `filter_poles`, `repetition`, and
`voice_cycle_position` dimensions. The last is populated modulo the recorded
8/16-voice count when unit metadata is available; otherwise it remains null so
the extractor cannot imply an unsupported physical voice identity.

Existing target/project data remains readable. Rev2-specific settings add
filter-pole selection, oscillator mix, and program level without changing
legacy serialized variants.

## Protocol suite

| Protocol | Rev2 purpose |
| --- | --- |
| `chain-loopback-v1` | Chain noise, spectrum health, and onset latency |
| `oscillator-static-v1` | Osc 1 saw/triangle/pulse chromatic reference |
| `oscillator-two-spotcheck-v1` | Isolated Osc 2 saw/triangle/pulse at MIDI 48/60/72 |
| `control-law-pitch-v1` | MIDI note and fine tune to Hz/cents |
| `oscillator-pwm-static-v1` | Pulse shape-mod law across pitch |
| `control-law-cutoff-v1` | Cutoff raw value to measured Hz |
| `control-law-resonance-v1` | Resonance/Q and self-oscillation onset |
| `filter-frf-v1` | 2-/4-pole magnitude response; phase explicitly unavailable |
| `amp-env-shape-v1` | Amplifier envelope timing and shape |
| `filter-env-shape-v1` | Filter envelope timing and cutoff motion |
| `lfo-rate-law-v2` | Long slow-rate takes and high-carrier FM sidebands for the full LFO law |
| `level-nonlinearity-v1` | Oscillator-mix position × program-level harmonic plane |
| `drift-longform-v1` | Long-form pitch/amplitude behavior at Slop 0/50/100% |
| `voice-variation-v1` | Three pitches × 32 repeated notes with Slop/unison disabled |

`drive-level-v1` is not a Rev2 protocol: the Rev2 has no Pro-2 Character Drive
stage. The new level protocol must not relabel normal program gain as Drive.

The voice study covers two complete allocation cycles even on a 16-voice unit.
The extractor reports candidate period-8 and period-16 residuals. It assigns a
voice period only when one residual is at least 20% lower than the other;
otherwise it publishes aggregate variation and `voice_identity_assigned=false`.
Failure to infer identities does not block the core profile.

## Phase 1 — synth-app preflight gate

1. Build the app and capture tool from the same recorded commit.
2. Run synth-app at 96 kHz with production/default oscillator and filter,
   default oversampling, a dedicated virtual MIDI input, and virtual audio
   output routed to `synth-capture`.
3. Create projects with target `rev2-emulation-v1`; pass the app commit through
   `--plugin-version`. Project provenance records the engine/filter defaults,
   oversampling policy, sample rate, and route names.
4. Run doctor, every Rev2-compatible protocol, `verify`, and `extract`.
5. Publish `research/reports/rev2-synth-app-preflight-v1.md/json` only after:
   - all cases and checksums are complete;
   - numeric output is finite;
   - saw, triangle, and pulse case labels match the decoded oscillator shape
     and show distinct, expected harmonic structure at matched pitches;
   - pitch and fine tune are coherent;
   - PWM, cutoff, envelope time, LFO rate, and program level follow their
     expected directions;
   - FRF phase remains null and carries the mono-recorder limitation.

The report labels all output `rev2-emulation-v1` and states that it validates
protocol usefulness, not hardware fidelity. A failed protocol blocks only its
matching hardware session until repaired and rerun.

## Phase 2 — hardware session runbook

Before the first take: warm up for at least 30 minutes, complete the operator
metadata, confirm 12-TET and calibration state, fix front-panel volume/cabling/
gain, select NRPN receive and the matching SysEx path, and pass device inquiry.
Create each hardware project with `--target-metadata` using
`research/profiles/rev2-target-metadata-example.json`; the metadata is
validated and included in the scientific fingerprint.

Sessions resume rather than restart:

1. **Oscillator foundation:** chain health, osc 1 static, three-pitch osc 2
   spot check, pitch law, PWM.
2. **Voices and stability:** bounded voice variation, then Slop long-form.
3. **Filter:** cutoff and resonance laws, then 2-/4-pole magnitude FRF.
4. **Modulation and level:** amplifier/filter envelopes, LFO rate, and
   level-nonlinearity plane.
5. **Closeout:** `status`, `verify`, extraction, checksum audit, and report.

No cabling, gain, sample-rate, calibration, or master-volume change is allowed
inside one profile. If one changes, create a new loopback and project set.

## Phase 3 — evidence and comparison

Publish compact manifests and summaries under the `rev2-v1` profile. Source
WAVs and regenerable binary arrays stay outside Git.

- `rev2-characterisation-v1.md/json` contains oscillator/control/filter/
  envelope/LFO/level/drift/voice findings and single-unit limitations.
- `rev2-app-hardware-gap-v1.md/json` is generated with:

  ```text
  synth-capture compare \
    --hardware <rev2-v1-project> \
    --emulator <rev2-emulation-v1-project> \
    --output <report-directory>
  ```

The comparison requires hardware first, emulator second, identical adapter
mapping fingerprints, protocol IDs/revisions, and case ordering. Deltas are
always `hardware - synth-app` and the artifact disposition is
`descriptive-only-not-a-fidelity-gate`.

## Completion criteria

- Both adapters, target-aware capabilities, new protocols, extractors, and
  comparison command pass focused and workspace tests.
- Complete synth-app preflight projects and report exist for every Rev2
  hardware protocol.
- Live identity/reset/panic smoke passes on the actual unit.
- All staged hardware projects pass `verify` and extraction.
- Hardware and paired gap reports are published with explicit source labels
  and mono-FRF limitations.
- Plan 08 and the master plan are updated with results rather than intentions.

## Out of scope

- Saw+triangle, exhaustive modulation matrix, effects, sequencer, arpeggiator,
  split/stack layers, and exhaustive stereo/pan behavior.
- Guaranteed physical voice identity when allocation periodicity is not
  observable.
- Claims about unit-to-unit variation from one instrument.
- Treating synth-app output as a Rev2 measurement or using app agreement as a
  model-promotion gate.

## References

- Sequential Prophet Rev2 User's Guide 1.2.4:
  <https://www.sequential.com/wp-content/uploads/2021/02/Prophet-Rev2-Users-Guide-1.2.4.pdf>
- Shared capture programme:
  [`08-full-voice-characterisation.md`](08-full-voice-characterisation.md)
- Pro-2 application and protocol implementation precedent:
  [`18-pro2-characterisation.md`](18-pro2-characterisation.md)
- Capture runbook:
  [`../../synth-capture/docs/characterise-a-synth.md`](../../synth-capture/docs/characterise-a-synth.md)
