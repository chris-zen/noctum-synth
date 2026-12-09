# synth-capture

Host-only tool that controls an external synth over MIDI, records audio input,
validates each take, and extracts pitch-conditioned cycles for oscillator
research. It does not host plugins and does not depend on Python at runtime.

**Characterise a synth (end-to-end):**
[`docs/characterise-a-synth.md`](docs/characterise-a-synth.md)

**Measure the Novation Peak's analog filter (`peak-v1`):**
[`docs/characterise-a-filter-peak.md`](docs/characterise-a-filter-peak.md)

Older reports and capture folders say `synth-app`; that is today's
`synth-desktop-prophet-rev2`.

Build and test with a locked lockfile:

```bash
cargo check -p synth-capture --locked
cargo test -p synth-capture --locked
```

## Virtual routing

```text
synth-capture MIDI out  ->  virtual MIDI port (exact name match)
                         ->  synth / plugin standalone
                         ->  virtual audio cable (e.g. BlackHole)
synth-capture audio in  <-  float32 @ protocol rate (Prophet5: 96 kHz)
```

Use a dedicated virtual MIDI bus and a loopback audio device so the capture
machine does not hear the take on speakers. Cursor / OS mic permission may be
required for the loopback input.

## CLI

```bash
cargo run --release -p synth-capture --locked -- devices
cargo run --release -p synth-capture --locked -- new \
  --project target/analog-osc/captures/prophet5-v1 \
  --target prophet5-v1 \
  --protocol oscillator-static-v1 \
  --midi-port "IAC Driver Bus 2" \
  --audio-device "BlackHole 2ch" \
  --input-channel 0 \
  --sample-rate 96000 \
  --plugin-version "3.0.0"

cargo run --release -p synth-capture --locked -- doctor --project target/analog-osc/captures/prophet5-v1
cargo run --release -p synth-capture --locked -- run --project target/analog-osc/captures/prophet5-v1
cargo run --release -p synth-capture --locked -- status --project target/analog-osc/captures/prophet5-v1
cargo run --release -p synth-capture --locked -- verify --project target/analog-osc/captures/prophet5-v1
cargo run --release -p synth-capture --locked -- retry --project target/analog-osc/captures/prophet5-v1 --failed
cargo run --release -p synth-capture --locked -- retry --project target/analog-osc/captures/prophet5-v1 --all
cargo run --release -p synth-capture --locked -- retry --project target/analog-osc/captures/prophet5-v1 --complete
cargo run --release -p synth-capture --locked -- retry --project target/analog-osc/captures/prophet5-v1 --session session-…
cargo run --release -p synth-capture --locked -- extract --project target/analog-osc/captures/prophet5-v1
cargo run --release -p synth-capture --locked -- compare \
  --hardware target/analog-osc/captures/rev2-hardware \
  --emulator target/analog-osc/captures/rev2-app \
  --output plans/analog-osc/research/reports
```

Hardware targets with a device-identity probe (e.g. `pro2-v1`) also need the
MIDI return path at project creation:

```bash
cargo run --release -p synth-capture --locked -- new \
  --project target/analog-osc/captures/pro2-v1 \
  --target pro2-v1 \
  --protocol oscillator-static-v1 \
  --midi-port "Pro 2 MIDI Out" \
  --midi-input-port "Pro 2 MIDI In" \
  --audio-device "Scarlett 2i2" \
  --input-channel 0 \
  --sample-rate 96000 \
  --plugin-version "hardware"
```

`--dry-run` works on `doctor` and `run` (no ports opened, no audio written).
`run --dry-run` needs no doctor record, so the complete case/parameter plan can
be validated before hardware is connected. A real `run` still requires a
passing compatible doctor record.

Global `--color auto|always|never` controls terminal styling. `--json` keeps
stdout machine-readable and disables animated bars. `NO_COLOR` overrides
`auto`. Non-TTY sessions emit bounded plain progress lines.

### Bounded runs and full-duplex loopback

Use `run --max-cases N` to capture at most N pending cases, including on resume.
For converter/cable measurements, create `chain-loopback-v1` with both
`--stimulus-output-device "EXACT OUTPUT NAME"` and `--stimulus-output-channel 0`.
That route selects silence, a generated impulse, and a 10-second exponential
sweep; without an output route, the research matrix measures silence and MIDI
note-on latency instead. The output route is fingerprinted, and take metadata
records the exact played buffer hash. Extraction verifies this reference and
reports latency-compensated transfer magnitude and phase by complex
sweep deconvolution. The routed doctor's probe is silence only.

New projects use `synth-capture-project-v3`, fingerprinting the full case matrix,
control configuration, capture routes, and build/unit provenance. Existing research v1 and Tier A v2
projects retain their original scientific and case fingerprints for verification
and extraction. Capturing against a changed adapter/mapping still requires a new
project. The revision-7 Arturia cutoff, resonance, and amplifier-envelope matrices
and Tier A extraction remain available alongside the expanded Pro-2/Rev2 catalog.

### Interruption and resume

Ctrl-C stops after the current take: note-off / panic, partial audio under
`incomplete/`, case marked interrupted, nonzero exit. On the next `run`,
completed hashes are verified, only non-complete cases restart, and completed
WAVs are never overwritten.

`retry` archives WAV/metadata under `superseded/<stamp>/` and returns cases to
`Pending` without recreating the project. Prefer `--failed` / `--case` /
`--session`; use `--all` or `--complete` only when intentionally redoing work.
Doctor record and `project.json` stay intact.

### Extract

`extract` requires every case `Complete` with matching WAV hashes (`verify`
equivalent). It writes under `<project>/derived/`:

- `{saw,triangle,pulse50}-cycles-v1.npz` — median cycles (normalized + raw),
  harmonics, pitch/role/normalization arrays
- `{saw,triangle,pulse50}-summary-v1.json` — per-note scalars and fingerprints

Parity fixtures live under `tests/fixtures/extraction/`.

## Prophet-5 V (v1)

**Identity:** this target is Prophet-5 V software, not Sequential
hardware. Do not treat derived cycles as Prophet-5 / Rev2 hardware references.
See [`docs/prophet5-v1-target.json`](docs/prophet5-v1-target.json).

### Absolute MIDI Learn

Import [`docs/Noctum-Characterisation.promidi`](docs/Noctum-Characterisation.promidi)
(absolute CC). Full CC / neutral table:
[`docs/prophet5-v1-mapping.md`](docs/prophet5-v1-mapping.md).

Fine Tune, Pulse Width, and Filter Env Amount are **not** MIDI-mapped (7-bit
cannot center). Confirm once per `doctor` / `run` session when prompted:

- Osc 2 Fine Tune `0.000`
- Osc 2 Pulse Width `50%`
- Filter Env Amount `5.0`

### Oscillator-2 reset

`reset()` drives every MIDI-reachable neutral in the mapping (osc 1 off, osc 2
level up, cutoff open, envelopes neutral, filter key follow off, etc.). Waveform
changes always send all three osc-2 switches. Changing any CC or neutral bumps
`ADAPTER_REVISION` and requires a new project.

Doctor probes must show three spectrally distinct osc-2 waves.

### Manual acceptance checklist

1. Import `.promidi` once; set manual center controls when prompted.
2. `devices` → `new` → successful `doctor`.
3. Capture a few cases, Ctrl-C, resume without rewriting completed files.
4. Complete all 226 cases; `verify` clean.
5. `extract` → three NPZs × 75 notes; spot-check cycles/spectra.
6. Record pass/fail + plugin/OS versions (see acceptance notes below).

## Sequential Pro-2 (v1)

**Identity:** this target is a Sequential (Dave Smith) Pro-2 hardware unit.
It is a different instrument from the Prophet Rev2 and from Prophet-5 V
software; never merge its captures with those profiles.

Transport is NRPN (preferred by the unit): 14-bit parameter number via
CC 99/98 and 14-bit value via CC 6/38, with a null-RPN deselect at the end
of `reset()`. `reset()` automates the full documented capture state (osc 1
nominal, osc 2–4 and sub silent, slop/glide/sync off, Character section
zero, feedback/distortion zero, delays zero, arp/seq off, last-note key
mode, Filter 1 only with frequency maximum, instant VCA envelope, centered
Filter-1 env amount, fixed voice volume). Capture runs on **osc 1**
(`preferred_capture_oscillator`), pulse width is NRPN shape-mod.

`doctor` sends a universal device-inquiry SysEx and verifies family
`0x2C` (Pro-2) and records the OS version; the probe fails loudly when the
unit does not identify, the MIDI input port is missing, or SysEx is
disabled. Required operator steps (prompted once per session): MIDI Param
Receive = NRPN/All, SysEx Enable = On, master tune centered, tuning table
12-TET, wheels centered, fixed master volume/gain/cabling, 20-minute
warm-up.

Live smoke before production capture: `devices` → `new` (with
`--midi-input-port`) → `doctor` identity probe and ten probes green →
capture a few cases → Ctrl-C → resume → `verify` clean.

## Prophet Rev2 and synth-desktop-prophet-rev2 rehearsal (v1)

`rev2-v1` is the hardware profile. It requires a MIDI return path and verifies
the official Rev2 device-inquiry family `0x2F`. `rev2-emulation-v1` emits the
same fingerprinted NRPN mapping but skips device identity so the real
`synth-desktop-prophet-rev2` can be driven through virtual MIDI/audio routing.

Hardware project creation also requires `--target-metadata <json>`. Start from
`plans/analog-osc/research/profiles/rev2-target-metadata-example.json`; the
tool requires voice count 8 or 16, at least 30 minutes of warm-up, and nonempty
model/serial/OS/calibration/MIDI/audio/gain fields. This metadata participates
in the scientific fingerprint.

Create emulation projects with the app/source commit in `--plugin-version`;
the project records production/default engine and filter selection, automatic
oversampling, 96 kHz, and route names as emulator provenance. Complete
`doctor`, `run`, `verify`, and `extract` for every Rev2-compatible protocol
before its hardware session. This validates transport and analysis usefulness,
not hardware fidelity.

Rev2-specific protocols are `level-nonlinearity-v1` (oscillator mix × program
level) and `voice-variation-v1` (three notes × 32 repetitions). Rev2
`filter-frf-v1` contains Filter 1 2-/4-pole cases and no Filter 2 cases.
`drive-level-v1` remains Pro-2-only.

`compare` accepts hardware first and emulator second. It requires identical
mapping fingerprints, protocol revisions, and case matrices, and writes
`rev2-app-hardware-gap-v1.{json,md}` with `hardware - synth-app` deltas (the label the reports carry) and a
descriptive-only disposition.

## Dependency policy

- Commit `Cargo.lock`; use `--locked` for build/test/docs commands.
- Crates.io + workspace paths only (`deny.toml` sources).
- `cargo deny check advisories bans licenses sources`
- `cargo vet check` (Mozilla + Google imports; exemptions are visible debt in
  `supply-chain/config.toml`, with notes on synth-capture direct pins)
- `cargo audit` (ignores aligned with `deny.toml` via `.cargo/audit.toml`)
- Review `Cargo.lock` and `cargo tree -p synth-capture -e features` on dependency
  changes; reject surprise networking, TLS, async runtimes, compression, or
  native libs beyond CPAL/MIDI platform backends.

```bash
cargo deny check advisories bans licenses sources
cargo vet check
cargo audit
cargo tree -p synth-capture -e features --locked
```

## Adding a target

1. Implement `SynthTarget` under `src/targets/` (descriptor, capabilities,
   reset, parameters, notes, panic / `prepare_session`, optional
   `operator_setup_steps`; optional `identity_probe_label` /
   `verify_identity` for hardware units with a device-inquiry reply).
2. Register in `targets::resolve_target`, `resolve_target_capabilities`,
   `resolve_target_audio_requirements`, and the CLI `build_live_target`
   dispatch.
3. Add mapping doc + optional Learn artifact; bump adapter revision on map
   changes.
4. Do not edit runner, audio ring, project persistence, or validation to teach
   a new synth MIDI dialect. NRPN targets reuse `targets::nrpn` helpers.

## Adding a protocol

1. Implement `CaptureProtocol` under `src/protocols/` (case matrix, roles).
2. Add a matching `CaptureExtractor` under `src/extraction/` if the protocol
   needs derived products beyond raw WAVs.
3. Wire CLI `new` / extract dispatch. Reuse the same project/transport/recorder.

The Plan 18 protocol suite uses one shared versioned JSON extractor with
protocol-specific metrics for control laws, PWM, filter magnitude, envelopes,
LFO rate, drive harmonics, and long-form drift. Every report includes target,
adapter, mapping, protocol, scientific-fingerprint, and WAV-checksum provenance.
VCA envelope cases can request a `release_capture` segment, which the runner
records after MIDI note-off into the same take.

The current recorder is mono. Independent internal-noise takes support filter
magnitude estimates, not coherent phase; the FRF report leaves phase null and
records that limitation rather than manufacturing a phase curve.

## Hardware provenance (Peak / Rev2)

Novation Peak and Prophet Rev2 adapters must document:

- Exact hardware revision / firmware / OS host used for the capture set
- MIDI path (DIN vs USB class-compliant) and audio interface identity
- Whether the take is single-voice / unison / stacked, and any factory init
- Mapping fingerprint + adapter revision in project metadata

Software-model captures (Prophet-5 V, etc.) must keep an explicit identity warning
so research consumers never confuse them with hardware measurements.

## Attribution (prior work)

The static chromatic capture grid and cycle-extraction numerics follow the
public **Korg Monologue** analog-VCO dataset and accompanying work by
Riccardo Simionato and Stefano Fasciani:

- Dataset (CC-BY-4.0): [DOI 10.5281/zenodo.15196138](https://doi.org/10.5281/zenodo.15196138)
- Record: <https://zenodo.org/records/15196138>
- Paper: <https://dafx.de/paper-archive/2025/DAFx25_paper_33.pdf>
- Companion code: <https://github.com/RiccardoVib/NeuralOSC>

`synth-capture` does **not** redistribute those pickle files. Prophet5 (and
future) takes are separate capture projects. The Monologue set remains the
hardware reference that this protocol is designed to be comparable with; use
their DOI/authors when discussing that dataset or methods derived from it.

## Tracked vs ignored artifacts

Tracked: crate source, schemas, target JSON, mapping docs, compact fixtures,
acceptance stubs. Ignored under `target/`: source WAVs, project state, derived
NPZ/banks (`target/analog-osc/…`).
