# Characterise a filter: Novation Peak

Records the Peak's analog filter as a reference, using the `peak-v1` target.

```text
devices → (new → doctor → run → verify → extract) × 7 protocols
```

Capture time is about 12 minutes of takes, plus setup and doctor probes.

## 1. What gets measured

| Protocol | Cases | Takes | Measures |
| --- | --- | --- | --- |
| `chain-loopback-v1` | 4 | 10 s | noise floor and note-on latency |
| `control-law-cutoff-v1` | 22 | 2 min | **self-oscillation pitch tracking**: Resonance max, no oscillator, Frequency swept |
| `control-law-resonance-v1` | 9 | 45 s | self-oscillation onset against Resonance (Frequency mid) |
| `filter-frf-v1` | 25 | 4 min | response at 4 cutoffs × 3 resonances, 12 and 24 dB low-pass, plus an open reference |
| `filter-resonance-level-v1` | 18 | 3 min | resonance peak and its compression at 3 noise levels × 5 resonances (24 dB) |
| `level-nonlinearity-v1` | 12 | 1 min | harmonics against oscillator mix and Patch Level |
| `drive-level-v1` | 16 | 1.5 min | harmonics against oscillator level (filter input) × Overdrive |

For saturation, read `drive-level-v1`: the mixer sits before Overdrive and the
filter. The Peak guide does not say where Patch Level acts, so do not read
`level-nonlinearity-v1` as a filter-input sweep.

Not covered: band-pass and high-pass shapes, envelopes, LFOs, and voice-to-voice
variation. The target pins Mono mode so every take uses the same voice.

## 2. Wiring

| Signal | Connection |
| --- | --- |
| MIDI | Scarlett 16i16 MIDI Out → Peak MIDI In (or the Peak's own USB port, named `Peak`) |
| Audio | Peak **Left** output → one Scarlett line input |
| Clock | Scarlett 16i16 at **96 kHz** (Focusrite Control 2 or Audio MIDI Setup) |

`--input-channel` is zero-based: Scarlett input 1 is `0`, input 3 is `2`.
Turn off Air, pads, direct processing and anything else that colours the input.

## 3. Operator setup

`doctor` and `run` print these steps and wait for Enter:

1. Note the Peak's serial number and firmware version.
2. Settings: `MidiChan = 1` (page 4/10), `CC/NRPN = Rec+Tran` (page 5/10),
   `Local = On`, `VolRange = 0dB` (page 8/10), default tuning table.
3. Press **Initialise** (Initialise Mode `IniPatch`), then leave the panel alone.
4. Check the MIDI encoding once (below).
5. Turn the Peak **MASTER** knob fully clockwise (end-stop) and leave it. Level comes
   from the Scarlett input gain only; fix it (see below).
6. Warm up for at least 30 minutes.

### Check the MIDI encoding once

Do this before the first capture. Novation's guide lists Filter Frequency as a
"CC pair" (CC 29 and 61) but does not say how the 0–255 value is split. The
adapter sends CC 29 = `value / 2` and CC 61 = `0` or `64` for the remainder.

With the Peak's MIDI Out (or USB) going to any MIDI monitor:

- Turn **Frequency** slowly. Expect CC 29 stepping through 0–127 and CC 61
  only ever 0 or 64. At the top: CC 29 = 127.
- Press **Slope**. Expect CC 99 = 0, CC 98 = 45, CC 6 = 0 or 1.

If either differs, stop and fix `noctum-capture/src/targets/peak_v1.rs` first.

### Set the level

The MASTER knob has no MIDI control, so it goes fully up, the one position that
is the same every time. Do not use the Peak's own level controls (VCA Gain,
patch level) to trim output: they may change where the signal saturates.
Trim with the Scarlett input gain instead, which is analog and after the Peak.
If a take clips at the Peak's output even with Scarlett gain at minimum, say so
rather than lowering a Peak parameter. Never touch the knob again after this.

Gain must stay the same for **all seven projects**, or their levels cannot be
compared. Before capturing, find the loudest sounds by hand: Resonance at
maximum with Frequency swept (self-oscillation), and Osc 1 at full level with
Overdrive at maximum. Set the gain so both peak around -6 dBFS. The runner
rejects clipped takes; the doctor also requires silence below -72 dBFS RMS.

## 4. Capture

Run from the repo root. First check the exact device names:

```bash
cargo run --release -p noctum-capture --locked -- devices
```

Set the session variables (change `PEAK_INPUT` and `PEAK_FW` to match). Keep
using the same shell, because every block below depends on them:

```bash
export PEAK_MIDI="Scarlett 16i16 4th Gen" PEAK_AUDIO="Scarlett 16i16 4th Gen" PEAK_INPUT=0 PEAK_FW="peak-os-X.Y" PEAK_ROOT=plans/analog-osc/research/captures/peak-v1
```

Each protocol is its own project with its own doctor record. `run --dry-run`
prints the plan and MIDI bytes without opening any port.

### 4.1 Chain check

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/chain-loopback" --target peak-v1 --protocol chain-loopback-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/chain-loopback"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/chain-loopback"
```

### 4.2 Self-oscillation pitch tracking

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/cutoff-law" --target peak-v1 --protocol control-law-cutoff-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/cutoff-law"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/cutoff-law"
```

Listen to or open a middle take. It should be a steady sine. The Peak guide
describes self-oscillation "whenever a signal is being passed through" the
filter, so if the takes are silent, say so before trusting this protocol.

### 4.3 Resonance law

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/resonance-law" --target peak-v1 --protocol control-law-resonance-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/resonance-law"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/resonance-law"
```

### 4.4 Frequency response

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/frf" --target peak-v1 --protocol filter-frf-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/frf"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/frf"
```

### 4.5 Resonance against input level

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/resonance-level" --target peak-v1 --protocol filter-resonance-level-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/resonance-level"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/resonance-level"
```

### 4.6 Mix and Patch Level

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/level" --target peak-v1 --protocol level-nonlinearity-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/level"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/level"
```

### 4.7 Input level × Overdrive

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/drive" --target peak-v1 --protocol drive-level-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --sample-rate 96000 --plugin-version "$PEAK_FW"
```

```bash
cargo run --release -p noctum-capture --locked -- doctor --project "$PEAK_ROOT/drive"
```

```bash
cargo run --release -p noctum-capture --locked -- run --project "$PEAK_ROOT/drive"
```

### Interrupted or bad takes

Ctrl-C, then `run` again to resume. Completed WAVs are never overwritten. To
redo failed takes, then `run` again:

```bash
cargo run --release -p noctum-capture --locked -- retry --project "$PEAK_ROOT/frf" --failed
```

## 5. Verify and extract

```bash
for p in chain-loopback cutoff-law resonance-law frf resonance-level level drive; do cargo run --release -p noctum-capture --locked -- verify --project "$PEAK_ROOT/$p" && cargo run --release -p noctum-capture --locked -- extract --project "$PEAK_ROOT/$p" || break; done
```

Each project gets `derived/<protocol>-summary-v1.json`:

| Protocol | Read |
| --- | --- |
| `control-law-cutoff-v1` | per-case `frequency_hz`, `self_oscillating`; aggregate `active_range_log2_fit` |
| `control-law-resonance-v1` | aggregate `self_oscillation_onset_normalized` |
| `filter-frf-v1` | per-case `magnitude_response` (dB against the `reference` take) |
| `filter-resonance-level-v1` | per-case `peak_gain_db`, `peak_frequency_hz` (reference matched by noise level) |
| `drive-level-v1`, `level-nonlinearity-v1` | per-case `harmonic_ratios`, `crest_factor`, `rms_dbfs` |

Check that `frequency_hz` in the cutoff sweep rises steadily with the setting;
a jagged curve points to the MIDI encoding or dropped messages.

Limits of these summaries (the WAVs are kept, so they can be re-analysed):

- `magnitude_response` is sampled about every 94 Hz, which is coarse at low
  cutoffs.
- Peak gain and response come from independent noise takes, so they scatter by
  a fraction of a dB, and give no phase.
- Self-oscillation pitch is the strongest FFT bin (about 0.7 Hz wide), which is
  coarse at the lowest cutoffs.

## 6. Optional: measure the interface itself

To remove the Scarlett's own response, patch a Scarlett line **output** back
into the same line input (Peak disconnected) and create a second chain project
with a stimulus route. Set `--stimulus-output-channel` (zero-based) to match the
cable, and restore the Peak cable without touching the gain.

```bash
cargo run --release -p noctum-capture --locked -- new --project "$PEAK_ROOT/interface-loopback" --target peak-v1 --protocol chain-loopback-v1 --midi-port "$PEAK_MIDI" --audio-device "$PEAK_AUDIO" --input-channel "$PEAK_INPUT" --stimulus-output-device "$PEAK_AUDIO" --stimulus-output-channel 0 --sample-rate 96000 --plugin-version "$PEAK_FW"
```

Then `doctor`, `run`, `verify` and `extract` it like the others.

## Source of the MIDI mapping

Novation *Peak User Guide* (`Peak 1.2 Manual - English.pdf`, from
[downloads.novationmusic.com](https://downloads.novationmusic.com/novation/synthesisers/peak)),
"MIDI parameters list", pages 40–43.

## 4A. Follow-up captures for the filter fit

Three further protocols refine the first set. Warm the Peak up for 30 minutes
first, set the MASTER knob fully up and leave it (it has no MIDI control; level comes
from the Scarlett input gain, see §3). The first seven projects were captured with
the knob elsewhere, so absolute levels do not compare across the two sets, and close every app that touches the audio
interface, because a second client resets the Scarlett to 48 kHz.

| Project | Protocol | Cases | What it answers |
| --- | --- | --- | --- |
| `self-oscillation` | `filter-self-oscillation-v1` | 74 | First oscillating raw resonance step at cutoff 0.3 / 0.5 / 0.7 (4-pole, no input), the oscillation frequency across steps, 2-pole oscillation, two noise-driven 2-pole takes |
| `resonance-level-v2` | `filter-resonance-level-v2` | 95 | Peak gain, peak frequency and 40–120 Hz passband gain per raw step and noise level (0.125–1.0) at cutoff 0.5, 4-pole |
| `stage-drive` | `filter-stage-drive-v1` | 16 | Saw on note 48, filter closed (cutoff 0.35 / 0.45, no resonance), level × Overdrive 0 / 33: harmonic ratios and RMS |

Run `self-oscillation` first. The `resonance-level-v2` sweep stops one step
below the 4-pole onset at cutoff 0.5, set by `RESONANCE_LEVEL_V2_LAST_RAW_STEP`
in `filter_resonance_level_v2.rs` (default 126 covers any onset).

A take counts as self-oscillating when its strongest 2^16-point Welch line is
at least 20 dB over the median spectral floor in the whole take and in each
quarter, holds at least half the spectral power, and has a block-RMS variation
of at most 0.15. A filter near onset ringing on its own noise is narrow and
tall but its envelope wanders, so it fails the last two tests; the raw numbers
are in the summary (`prominence_db`, `line_power_fraction`, `rms_block_cv`).
