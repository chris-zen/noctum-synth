# Plan 08 Rev2-self live adapter smoke

Date: 2026-08-15

This is live transport and adapter evidence against `synth-app`, not a
Sequential Prophet Rev2 measurement. The route was:

```text
noctum-capture -> IAC Driver Bus 3 -> synth-app rev2-v1 MIDI decoder
synth-app -> BlackHole 2ch -> noctum-capture at 96 kHz float32
```

The target was `rev2-v1`, adapter revision 3. Revision 3 replaces the partial
reset with a complete NRPN reset of both layers, including Oscillator 2 fine
tune, LFOs 1-4, all free and dedicated modulation slots, filter audio
modulation, velocity routings, effects, unison, arpeggiator, sequencers, and
program-global layer state. Live performance controllers and pitch bend are
also neutralised.

## Superseded waveform-fidelity note

The 2026-08-15 bounded projects under
`plans/analog-osc/research/captures/rev2-self-synth-app-20260815/` remain valid
transport/reset evidence (adapter revision 3, mapping fingerprint unchanged:
NRPN max `99`, reset raw `50`). Their waveform-fidelity evidence is
**superseded** by the Shape Mod centering fix (`raw/100`, internal center
`0.5`). They are replaced by the verified projects under
`plans/analog-osc/research/captures/rev2-self-synth-app-shape-mod-fix-20260815/`
with plugin-version label
`synth-app workspace shape-mod-percent-v2 2026-08-15`.

## Doctor

Each fresh protocol project received its own fingerprint-bound doctor record.
All six doctors passed 10/10 probes. Across the repeated runs, measured pitch
error remained between -0.2 and +1.2 cents. The earlier +143-cent result from
factory program 001 is invalidated because adapter revision 1 did not reset the
complete patch state.

## Bounded protocol evidence

`run --max-cases 2` captured two pending cases per project:

| Protocol | Result |
| --- | --- |
| `oscillator-static-v1` | 2/2 captured; verify passed |
| `control-law-pitch-v1` | 2/2 captured; verify passed |
| `control-law-cutoff-v1` | 2/2 captured; verify passed |
| `control-law-resonance-v1` | 2/2 captured; verify passed |
| `amp-env-shape-v1` | 2/2 captured; verify passed |
| `lfo-rate-law-v1` | 2/2 captured; verify passed |

All 12 post-fix takes passed capture validation without retry or clipping, and
all six projects passed checksum/metadata verification. The replacement root
is
`plans/analog-osc/research/captures/rev2-self-synth-app-shape-mod-fix-20260815/`.

Extraction was deliberately not forced: extractors reject incomplete projects,
and each bounded project retains pending cases. This proves the completeness
guard and prevents rehearsal output from being mistaken for a finished
scientific dataset. Full extractor paths are already covered by automated tests
and completed Arturia projects.

## Claim boundary

This closes the Rev2 MIDI mapping/reset and host-routing rehearsal gate for the
minimum-day Pro 2 protocol set. It does not validate a physical Rev2 or Pro 2,
does not produce model-fitting data, and does not replace the unit-session
runbook. The post–Shape Mod replacement smoke projects are green but remain
incomplete rehearsal datasets.
