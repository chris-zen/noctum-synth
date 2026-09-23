# Rev2 synth-app preflight acceptance v1

State: **acceptance contract ready; live virtual-MIDI/audio run pending**.

This is not a result report. It prevents an unrun or partial synth-app session
from being mistaken for evidence. The result filenames
`rev2-synth-app-preflight-v1.md/json` are created only after the gates below
pass against target `rev2-emulation-v1`.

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
