# Rev2 synth-app preflight audit v1

**Source:** `rev2-emulation-v1` software emulation. These are not Prophet Rev2
hardware measurements. **Scientific gate: not passed.** Capture integrity
passed, but four analysis methods, one planned coverage check, and one
provenance detail need correction
before this run can authorize hardware capture. The machine-readable results are
in [the companion JSON](rev2-synth-app-preflight-audit-v1.json); the local WAVs
remain under `target/analog-osc/captures/rev2-emulation-v1-adapter4-diagnostics-20260924/`.

## Coverage and provenance

All **535/535** cases in 13 protocols are complete; all 13 doctors and
re-run verifications pass. Extraction covers every case: 225 pitched static
oscillator cases plus silence, and the complete case matrix for each of the
other 12 protocols. No emitted numeric value is non-finite. The project
records each WAV checksum; the full case list and per-protocol counts are in
the JSON.

The app session used BLEP oscillators, Gain-Limited TPT filter, automatic
oversampling, 96 kHz, IAC Driver Bus 2 MIDI, and BlackHole 2ch audio. The
adapter revision is **4** with mapping fingerprint
`10347a9391788a81259966a5a141f043fa900cccdd47e222a65ca1e90f132165`.
The project records source commit `5612df6286d290fd242b34dd4959e7b29a1caf17`
with a dirty-worktree marker and running-app PID 65511. The executable was
already running when capture-tool binaries were rebuilt, so its exact binary
hash was not established. That limits exact reproducibility, even though the
settings and routing are recorded.

## Results that support the protocol

- **Waveform identity and pitch.** At MIDI 60, saw's second harmonic is
  −7.0 dB relative to its fundamental, while triangle and pulse50 are
  −110.6 and −104.7 dB. Their odd-harmonic slopes also differ: third
  harmonic −19.1 dB for triangle versus −9.5 dB for pulse50. This directly
  checks the corrected NRPN shape mapping, not merely the case labels. The
  same second-harmonic separation holds at MIDI 48 and 72 (triangle below
  −102 dB and pulse below −96 dB).
  Across the 225 static pitches, maximum absolute pitch error is **0.113
  cents**; the pitch-law fit is 0.999992 semitones per MIDI note and fine-tune
  is 49.995 cents per normalized unit.
- **PWM and level.** Median measured duties for requested 0.10, 0.25, 0.50,
  0.75, and 0.90 are 0.1001, 0.2500, 0.5000, 0.7397, and 0.8896. They are
  monotonic at all six tested pitches. Program level increases RMS within
  each oscillator-mix condition; at mix 0, 25% to 100% changes −37.34 to
  −25.37 dBFS. This is a mixer/program-output test, **not** a Pro-2 Drive
  measurement.
- **Filter and envelopes.** Cutoff-derived frequency is nondecreasing;
  2-pole and 4-pole FRF cases are both present (12 each), with the expected
  steeper 4-pole attenuation. All FRF phase fields are null, correctly
  reflecting the mono-recorder limitation. Amp attack 10–90% rises from
  0.002 to 4.77 s across its sweep. Measured release 90–10% rises 0.080,
  0.394, and 1.208 s for 25%, 50%, and 75%; 100% does not reach 10% within
  its capture window and is reported null. Filter-envelope decay half-times
  rise 0.149, 0.491, and 1.344 s for 25%, 50%, and 75%; 100% is likewise
  right-censored.
- **Drift and allocation.** Slop 0/50/100 yields within-note drift SD
  0.114/0.870/3.885 cents. The 96 repeated-note captures are complete, but
  no physical voice identity should be inferred from the app. Separating
  pitches gives within-pitch frequency SD of 0.113 cents at MIDI 36 and
  effectively zero at MIDI 60 and 84. Chain-loopback note onset is 8–13 ms.

![Matched oscillator harmonics](../plots/rev2-preflight-harmonics-v1.svg)

![PWM response](../plots/rev2-preflight-pwm-v1.svg)

![Filter response and amplifier envelope](../plots/rev2-preflight-filter-envelope-v1.svg)

![Program level and within-pitch voice spread](../plots/rev2-preflight-level-voice-v1.svg)

## Why the scientific gate remains closed

1. **LFO rate extraction aliases.** The trajectory samples frequency every
   1024 frames at 96 kHz, giving a 46.875 Hz Nyquist limit. Its reported
   rates rise through raw 192 (~42.1 Hz), then fall to 38.1 and 23.3 Hz at
   raw 224 and 255. This is an extractor artifact: upper sidebands occur
   150.0 and 499.9 Hz above the carrier, respectively, near the decoder
   targets. At raw 0 and 32, the 8 s capture is too short to resolve the slow
   rate and the extractor returns null. Those sideband checks were searched
   near decoder-predicted frequencies, so they corroborate control but are
   not an independent full-range rate-law estimate. A revised estimator and
   longer low-rate capture are needed.
2. **Resonance onset is false at zero.** The current extractor labels a
   −221 dBFS numerical residue in raw 000 as self-oscillation, so its
   aggregate onset is 0.0. A clearly audible oscillation signal first
   appears at raw 112, normalized **0.882**, at −36.1 dBFS. A documented
   signal/noise threshold and persistence check are required; 0.882 is a
   screening observation, not yet a calibrated onset estimate.
3. **Voice variation aggregate mixes pitches.** The extractor combines MIDI
   36, 60, and 84 before converting to cents, yielding a meaningless
   1972.7-cent SD and equally meaningless period-8/16 residuals. It must
   center each pitch separately and only then test allocation periodicity.
   Its current `voice_identity_assigned=false` is appropriately cautious.
4. **Low cutoff and fitted law lack resolution.** Eight low-control cases
   collapse to the same 23.4375 Hz spectral bin, and the one-line log-law fit
   has a 1044-cent RMS residual. The nondecreasing trend is credible, but
   neither the low-end detail nor that global fit is useful as a Rev2 control
   law without a longer-window spectral estimate and a more suitable model.
5. **Exact app binary provenance is missing.** The recorded source commit is
   dirty, and the running executable's hash was not captured. A clean or
   fingerprinted app build is needed for a fully reproducible final pass.
6. **Oscillator 2 spot checks were not captured.** All 225 static pitched
   cases target oscillator 1. Plan 19 also calls for three-pitch oscillator-2
   spot checks before hardware capture; the current protocol matrix has zero
   oscillator-2 cases. They need a versioned case matrix and live rehearsal.

![Cutoff trend and resonance signal level](../plots/rev2-preflight-filter-control-v1.svg)

![LFO extractor versus decoder target and sideband checks](../plots/rev2-preflight-lfo-rate-v1.svg)

The corrected waveform transport, capture routing, and most metric families
are useful. The six issues above must be resolved and re-extracted or
recaptured as appropriate before publishing the passing
`rev2-synth-app-preflight-v1.md/json` artifacts or entering hardware capture.
