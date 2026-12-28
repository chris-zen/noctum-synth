# DSI Pro 2 (`pro2-v1`) scarce-session runbook

Use this checklist to leave a scarce Pro 2 session with attributable,
resumable Tier A projects. One directory is one physical unit and one protocol;
never reuse it for another serial number, firmware, interface path, or gain.

The adapter identity is **DSI Pro 2 hardware**, not Prophet Rev2, Prophet-5,
or an Arturia plugin. It uses Oscillator 1 and the NRPN map from the Pro 2
Operation Manual 1.2. Record the OS actually installed on the unit; do not
update it during the booking merely to match an example.

## Before the clock starts

- Rehearse the complete CLI with `doctor --dry-run` and `run --dry-run` for
  every intended protocol.
- Prepare a 96 kHz native-float32 audio input and an exact-name MIDI output.
- Decide and write down interface model/serial, cable path, input channel, and
  fixed gain. Disable interface DSP, automatic gain, and normalization.
- If attempting `chain-loopback-v1`, identify the exact 96 kHz float32 output
  device/channel feeding the same converter/cabling path. `noctum-capture`
  generates and synchronously plays the impulse/sweep, records the played
  buffer hash, and extracts a deconvolved transfer function. Rehearse that
  full-duplex route before the scarce session; hardware timing is not yet
  claimed by the software tests.
- Bring a fallback recorder. If automation fails, preserve 96 kHz float WAVs,
  stimulus/control values, timestamps, and the metadata below; do not invent a
  completed project state around manual recordings.

## Unit metadata and warm-up

1. Photograph the rear serial label and the Global/OS version screen.
2. Record date, operator, unit serial, installed firmware, recent calibration
   or tuning state, room temperature if known, audio interface identity,
   analog/USB MIDI path, input channel, and fixed gain.
3. Power the Pro 2 on and warm it for at least 30 minutes. Do not calibrate or
   retune halfway through the profile.
4. From the panel, set **Global MIDI Parameter Receive = NRPN**. The manual's
   global parameter for this setting is ignored on receive, so the adapter
   cannot set it remotely.
5. Disable local arpeggiator/sequencer activity and disconnect sustain/expression
   sources. The adapter also sends panic and resets sequencer, delays, drive,
   feedback, extra oscillators, envelopes, filters, and LFO state per take.

Encode both identity fields in `--plugin-version`, whose legacy name is retained
for project compatibility:

```text
firmware=ACTUAL_OS_VERSION;unit=ACTUAL_SERIAL
```

## Discover and freeze routing

From the repository root:

```bash
cargo run --release -p noctum-capture --locked -- devices
```

Copy the MIDI and audio names exactly. Monitor the raw input while playing a
note: no clipping, no noise gate, no stereo downmix surprise, and enough
headroom for resonant/filter cases. Once the first project starts, do not change
cabling, interface clock, input channel, or gain.

Choose a durable unit root such as:

```bash
CAPTURE_ROOT="plans/analog-osc/research/captures/pro2-SERIAL-YYYYMMDD"
```

Each protocol is a child project. Create one with this exact pattern:

```bash
cargo run --release -p noctum-capture --locked -- new \
  --project "$CAPTURE_ROOT/control-law-pitch-v1" \
  --target pro2-v1 \
  --protocol control-law-pitch-v1 \
  --midi-port "EXACT MIDI OUTPUT NAME" \
  --audio-device "EXACT AUDIO INPUT NAME" \
  --input-channel 0 \
  --sample-rate 96000 \
  --plugin-version "firmware=ACTUAL_OS_VERSION;unit=ACTUAL_SERIAL"
```

For `chain-loopback-v1` only, also pass the immutable playback route:

```text
  --stimulus-output-device "EXACT AUDIO OUTPUT NAME" \
  --stimulus-output-channel 0
```

Create separate projects by replacing both occurrences of the protocol ID:

```text
chain-loopback-v1
oscillator-static-v1
control-law-pitch-v1
control-law-cutoff-v1
control-law-resonance-v1
amp-env-shape-v1
lfo-rate-law-v1
oscillator-pwm-static-v1
filter-env-shape-v1
```

Do not recreate a project to resume it. Its scientific fingerprint binds the
case matrix, adapter/map revision, exact routing, channel, target version/unit,
and capture configuration.

## Rehearsal, capture, and recovery

For a software rehearsal, bound the number of newly captured pending cases
without weakening the immutable project or resume rules:

```bash
cargo run --release -p noctum-capture --locked -- run \
  --project "$CAPTURE_ROOT/control-law-pitch-v1" \
  --max-cases 2
```

`--max-cases` counts captures, not already-complete cases. A bounded project is
valid transport/adapter smoke evidence, but remains incomplete and cannot be
extracted or cited as a scientific dataset.

For every project, substitute its path below:

```bash
cargo run --release -p noctum-capture --locked -- doctor --dry-run \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"
cargo run --release -p noctum-capture --locked -- run --dry-run \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"

cargo run --release -p noctum-capture --locked -- doctor \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"
cargo run --release -p noctum-capture --locked -- run \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"

cargo run --release -p noctum-capture --locked -- status \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"
cargo run --release -p noctum-capture --locked -- verify \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"
cargo run --release -p noctum-capture --locked -- extract \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"
```

Ctrl-C stops after the active take, sends note-off/panic, and leaves resumable
state. Run the same `run` command again; completed WAVs are checksum-verified
and not overwritten. For rejected or visibly bad takes:

```bash
cargo run --release -p noctum-capture --locked -- retry \
  --project "$CAPTURE_ROOT/control-law-pitch-v1" --failed
cargo run --release -p noctum-capture --locked -- run \
  --project "$CAPTURE_ROOT/control-law-pitch-v1"
```

Use `retry --case CASE_ID` for a known bad take. Retried audio is archived under
`superseded/`; do not use `--all` merely to recover an interruption.

After each protocol, save the `status`, `verify`, and `extract` output in the
session notes. A usable derived artifact must retain target/adapter/protocol
revisions, mapping and scientific fingerprints, WAV checksums, native NRPN
values, and residuals.

## Time-boxed order

The matrix is deterministic, but live duration includes MIDI settling, capture,
validation, and occasional retry. Stop a lower-priority project cleanly rather
than rushing metadata or changing gain.

| Priority | Project | Session budget | Keep if time is short |
| ---: | --- | ---: | --- |
| 0 | Warm-up, photos, metadata, gain check | 35–45 min | Always |
| 1 | `chain-loopback-v1` | 10–15 min | Only if external stimulus workflow was rehearsed |
| 2 | `oscillator-static-v1` | 35–45 min | Yes; Pro 2 digital-oscillator baseline |
| 3 | `control-law-pitch-v1` | 15–25 min | Yes |
| 4 | `control-law-cutoff-v1` | 20–30 min | Yes |
| 5 | `control-law-resonance-v1` | 15–25 min | Yes |
| 6 | `amp-env-shape-v1` | 20–30 min | Choose this as the minimum-day envelope |
| 7 | `lfo-rate-law-v1` | 15–25 min | Yes; slow-rate cases use longer captures |
| 8 | `oscillator-pwm-static-v1` | 15–25 min | Spare time |
| 9 | `filter-env-shape-v1` | 20–30 min | Spare time; current output is an amplitude-envelope proxy |

A minimum useful day is oscillator static, pitch, cutoff, resonance, one
envelope, and LFO after metadata/gain setup. A complete Tier A day adds PWM,
the second envelope, and a properly rehearsed loopback. Reserve the remaining
booking time for verification, selective retries, and copying the entire unit
root to a second storage device.

## Stop conditions and fallback takes

Stop and diagnose before continuing if `doctor` identifies the wrong port,
sample format/rate, silence, clipping, or implausible pitch; if the panel is not
receiving NRPN; or if any supposedly fixed routing/gain changes. Start a new
unit/session root if scientific identity or the analog/audio path changes.

If the live adapter fails and cannot be repaired within the time box, capture
manual fallback WAVs in priority order: one clean saw/triangle/pulse note per
octave, pitch anchors, cutoff sweep, resonance sweep, amp-envelope extremes,
slow/mid/fast LFO, and pulse-width anchors. For every file record exact panel
values, MIDI note/velocity, note-on/off timing, sample rate/format, gain, unit
serial/firmware, and whether the preset was reinitialized. These WAVs are
evidence for later import tooling, not automatically equivalent to a verified
`noctum-capture` project.

## End-of-session acceptance

- Every attempted project has an honest `status`; no failed/interrupted case is
  described as complete.
- `verify` is clean for completed projects and `extract` artifacts exist.
- Unit serial/firmware and fixed routing/gain are recorded outside the mutable
  state file as well as in project identity.
- Source projects, logs/notes, photographs, derived JSON, and fallback WAVs are
  copied before dismantling the rig.
- Chain loopback and filter-envelope proxy limitations are carried into any
  later modeling claim.
