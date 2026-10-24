# Rev2 synth-app preflight acceptance v1

State: **acceptance contract ready; full adapter-4 capture audited but not
accepted**. See [the result audit](rev2-synth-app-preflight-audit-v1.md) for
535/535 verified cases, six plots, and the open scientific/provenance issues.

This is not a result report. It prevents an unrun or partial synth-app session
from being mistaken for passing evidence. The passing result filenames
`rev2-synth-app-preflight-v1.md/json` are created only after the gates below
pass against target `rev2-emulation-v1`; the current failed review uses the
distinct `rev2-synth-app-preflight-audit-v1.md/json` names.

## Required provenance

- App/source commit passed as the capture project's `--plugin-version`.
- Target, adapter revision, mapping fingerprint, protocol revision, scientific
  fingerprint, 96 kHz sample rate, MIDI route, audio route, production/default
  oscillator and filter, and oversampling policy.
- WAV checksum for every completed case.

## Required gates

- Doctor, run, status, verify, and extract pass for every Rev2-compatible
  protocol listed in `profiles/rev2-characterisation-v1.json`.
- Every derived case is present and every emitted numeric metric is finite.
- Saw, triangle, and pulse labels match the decoded Rev2 oscillator shape;
  matched-pitch recordings show the expected distinct harmonic structure.
- Static/pitch cases remain within their configured pitch tolerance.
- Fine tune, pulse width, cutoff, envelope-time, LFO-rate, and program-level
  sweeps follow the expected direction; exceptions must be case-specific and
  explained rather than hidden by an aggregate.
- Rev2 FRF cases contain Filter 1 2-pole and 4-pole conditions, contain no
  Filter 2 conditions, and publish null phase with the mono-recorder caveat.
- Voice variation publishes period-8/period-16 residuals and assigns no voice
  identity unless the guarded inference rule passes.

Passing this contract authorizes matching hardware protocols. It does not
measure or validate Prophet Rev2 fidelity.
