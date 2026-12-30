# noctum-tools

Host-only binaries for performance checks, DSP measurements, and prototyping
against [`noctum-core`](../noctum-core) and
[`noctum-hesper`](../noctum-hesper). Not published; keeps both free of Cargo
examples and host CLIs.
*Layer: host tooling. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```bash
cargo run --release -p noctum-tools --bin <name> [-- args...]
```

## Tools

| Binary | Purpose |
| --- | --- |
| [`filter_perf`](src/bin/filter_perf.rs) | Filter model timing (ns/sample-block, buffer estimates) |
| [`voice_block_perf`](src/bin/voice_block_perf.rs) | `noctum_hesper::instrument::VoiceBlock` render timing for neutral / active / modulation / self-osc cases |
| [`filter_measurements`](src/bin/filter_measurements.rs) | Deterministic per-model gain, slope, and self-oscillation metrics |
| [`filter_survey`](src/bin/filter_survey.rs) | Per-model CSV: resonance peaks across cutoffs, passband level vs resonance, saturation vs input level, self-oscillation tracking and onset |
| [`sample_rate_quality`](src/bin/sample_rate_quality.rs) | Offline spectral CSV for candidate sample rates (oscillator / filter / effects) |
| [`analog_osc_research`](src/bin/analog_osc_research.rs) | Registered oscillator renderer, metrics/artifacts, and Plan 12 diagnostic CSV |
| [`generate_wavetable_bank`](src/bin/generate_wavetable_bank.rs) | Write retained **ideal** f32 (and Q15 comparison) wavetable bank files |
| [`wavetable_listening_samples`](src/bin/wavetable_listening_samples.rs) | Short WAV listening samples for the wavetable prototype report |
| [`factory_corpus_acceptance`](src/bin/factory_corpus_acceptance.rs) | Full 512-program, two-layer topology/filter acceptance with per-program CSV |
| [`sequencer_perf`](src/bin/sequencer_perf.rs) | Callback timing with patterns running |
| [`export_rev2_patches`](src/bin/export_rev2_patches.rs) | Decode Rev2 Program Data SysEx into two-layer patch JSON |
| [`noctum_device`](src/bin/noctum_device.rs) | Read, write, back up and restore the programs of a Noctum device over MIDI |
| [`noctum_protogen`](src/bin/noctum_protogen.rs) | Regenerate the messages of `noctum-protocol` from its schema (needs `protoc`) |
| [`retrieve_rev2_program`](src/bin/retrieve_rev2_program.rs) | Request Rev2 program(s) over MIDI (single or bulk banks) into `.syx`; optional byte compare |
| [`reverb_lab`](src/bin/reverb_lab.rs) | WAV listening samples and impulse-response measurements of every reverb algorithm |
| [`parallel_torture`](src/bin/parallel_torture.rs) | Worst-case patch timing, serial against a `noctum-parallel` pool of each thread count, with a bit-identity check per row |
| [`separate`](src/bin/separate.rs) | Extract a bass, lead or other part from a stretch of a WAV file with [`noctum-analysis`](../noctum-analysis) |
| [`hesper_demo`](src/bin/hesper_demo.rs) | The Hesper sounds of the landing page, written in the tool, as stereo WAV files into `target/hesper-demo` (`--out`); `docs/make-audio.sh` encodes them |
| [`selkie_loudness`](src/bin/selkie_loudness.rs) | Loudness of [`noctum-selkie`](../noctum-selkie) for each exciter and resonator over notes and macro settings, and how much each quarter of a knob's travel changes the sound. `--max-spread <dB>`: fail if the sounds with a resonator, of all engines together, spread wider than this |
| [`selkie_render`](src/bin/selkie_render.rs) | WAV demos of the exciter/resonator instrument [`noctum-selkie`](../noctum-selkie), played through its engine. No args: demo set into `target/selkie`, the last four of the arpeggiator, of the delay and reverb (in mono), of the clock-synced LFO and of the settings of each engine; `--exciter saw\|noise\|mallet\|fm\|wavetable\|additive --resonator dry\|string\|modal\|filter\|comb\|tube` with `--colour --shape --contour --structure --brightness --damping` (0 to 1), and `--route <source>:<destination>:<amount>` (repeatable, such as `lfo:pitch:0.2`) with `--lfo-rate --mod-wheel --aftertouch`, `--set <key>=<value>` for any parameter (repeatable, such as `filter_mode=band`) and `--sweep <key>` to move one over its range: one phrase into `custom.wav`. `--factory`: each factory patch into `factory/<folder>/<name>.wav`, at the level it plays. `--sequences`: four bars of each factory sequence into `sequences/`, its notes moved by `--transpose <semitones>` |
| [`talos_render`](src/bin/talos_render.rs) | WAV files of the drum synth [`noctum-talos`](../noctum-talos), played through its engine: a soft and a hard hit of each factory sound and the default kit and the factory kits played by their sequencers, four bars of each pattern, into `target/talos` or `--out <dir>`, with their peaks. `--cost`: writes nothing and prints the share of real time that a voice takes with each model |

### `noctum_device`

```bash
cargo run --release -p noctum-tools --bin noctum_device -- info
```

The other commands: `select <instrument>`, `list <instrument> <bank>`,
`get <instrument> <place> <file>`, `send <file> [place]`,
`store <instrument> <place>`, `delete <instrument> <place>`,
`backup <directory>` and `restore <directory>`. A place is `edit`, for the sound
that plays, or `bank:program`, both from 1. A file ending in `.syx` holds the
SysEx messages; any other holds the program itself (`.nctm`). `--port` chooses
the MIDI port by part of its name.

### `parallel_torture`

```bash
cargo run --release -p noctum-tools --bin parallel_torture -- [--threads 1,2,3,4] [--slice 32] [--period 512] [--periods 600] [--modes stack,normal,split] [--oversampling off,x2,x4] [--spin-us 50] [--first-worker-cpu 2]
```

Each row is one case at one thread count: average, p95 and worst period in µs,
the share of the period budget, the speed-up over the serial render and
`identical=true` when the samples match the serial ones bit for bit. A build
shape is chosen with features, for example the Mini's voice blocks:
`--features noctum-hesper/voice-block-4`.

### `separate`

```bash
cargo run --release -p noctum-tools --bin separate -- <track.wav> --start 1:23 [--end 1:31] [--target bass] [--low 28 --high 52] [--out target/separated]
```

Experimental: the extraction is not good enough on real tracks yet, and the apps
do not use it.

Writes the region, the extracted part and the region without it, then prints a
quality verdict and the notes heard. Targets are `bass`, `lead`, `harmonic`,
`percussive`, `centre` and `side`. `--low` and `--high` bound the fundamental of
a bass or lead (MIDI numbers), which helps when the octave is wrong.

### `reverb_lab`

```bash
cargo run --release -p noctum-tools --bin reverb_lab -- <output-dir> [--decay 1.8] [--damping 4000] [--rate 48000] [--impulse response.wav]
```

Writes `dry.wav` (a click, two plucked chords and a noise hit) and the same
phrase through each algorithm, then prints each impulse response's level
relative to the Schroeder, RT60, time to a dense echo pattern, left/right
correlation and host cost. `--impulse` gives the convolution a recorded
response (a PCM or float WAV at `--rate`) in place of its built-in noise.

### `filter_perf`

```bash
cargo run --release -p noctum-tools --bin filter_perf
cargo run --release -p noctum-tools --bin filter_perf -- <filter-model-name>
```

Optional first argument limits the run to one `FilterType` name.
Rows ending in `_off` run without oversampling, as the Daisy does.

### `voice_block_perf`

```bash
cargo run --release -p noctum-tools --bin voice_block_perf
cargo run --release -p noctum-tools --bin voice_block_perf -- <control-divisor> [analog|measured]
```

Optional first argument is the control-rate divisor (default `1`: modulation at the sample rate).
The second argument selects `analog` (default) or `measured`. Each case warms up
for 4,096 samples before timing 200,000 samples. It requires core profiling to be
compiled out. For timing scopes, feature rules, and comparison methodology, read
the [performance measurement guide](../hardware/daisy/firmware/PERFORMANCE.md).

### `filter_measurements`

```bash
cargo run --release -p noctum-tools --bin filter_measurements
```

### `filter_survey`

```bash
cargo run --release -p noctum-tools --bin filter_survey
cargo run --release -p noctum-tools --bin filter_survey -- [--rate=<hz>] <response|level|tracking|all> [<filter-model-name>]
```

Prints CSV sections for every implemented model except Pass Through, at 48 kHz
or at `--rate` (24000 is the Daisy Micro 4 DSP rate).
`response` covers oversampling Off and Auto; `level` and `tracking` use Off,
the Daisy setting.

### `sample_rate_quality`

```bash
cargo run --release -p noctum-tools --bin sample_rate_quality
```

Prints CSV to stdout (alias / fundamental / image metrics across rates).

### `analog_osc_research`

Use `--list` for stable research model IDs. Plan 13 adds
`nonlinear-phase-blep-v1` (`prototype=0|1`) and the rejected but reproducible
`lp-blit-v1` (`harmonics=1..64`, `alpha=0.01..10`). Both are isolated scalar
research models; neither changes the live synth selector. The Plan 12 gray-box
model also accepts `--trace-csv <path>` to record capacitor, comparator,
raw/corrected output, bounded event count, and fractional event offset.

```bash
cargo run --release -p noctum-tools --bin analog_osc_research -- --list
cargo run --release -p noctum-tools --bin analog_osc_research -- \
  --model korg-monologue-gray-box-saw-core-v1 --waveform saw \
  --frequency 997 --samples 256 --trace-csv /tmp/gray-box.csv

cargo run --release -p noctum-tools --bin analog_osc_research -- \
  --model nonlinear-phase-blep-v1 --waveform pulse --shape 0.7 \
  --frequency 220 --param prototype=1
```

Plan 13 metrics, limits, and disposition are documented in
[`../plans/analog-osc/research/reports/nonlinear-phase-lp-blit-v1.md`](../plans/analog-osc/research/reports/nonlinear-phase-lp-blit-v1.md).

### `generate_wavetable_bank`

Uses the ideal reference implementation in `noctum-research::ideal_wavetable`.
`noctum-tools` depends directly on `noctum-research` for experimental models and
comparison infrastructure.

```bash
cargo run --release -p noctum-tools --bin generate_wavetable_bank
cargo run --release -p noctum-tools --bin generate_wavetable_bank -- <output-directory>
```

Default output directory: `target/wavetable-prototype`.

### `wavetable_listening_samples`

```bash
cargo run --release -p noctum-tools --bin wavetable_listening_samples
```

Writes WAVs under `plans/wavetable-listening/`.

### `factory_corpus_acceptance`

```bash
cargo run --release -p noctum-tools --bin factory_corpus_acceptance -- \
  reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx \
  target/factory-corpus.csv
```

Runs constrained Layer A/B and stored Normal/Stack/Split scenarios through the
Analog OTA Lite (the Micro models' filter) and Transistor Ladder filters. It
validates the official mode
distribution and four documented factory regressions, then writes peak/RMS,
active-layer voices, non-finite count, limiter engagement, names, and host
callback timing for every program.

### `export_rev2_patches`

```bash
cargo run --release -p noctum-tools --bin export_rev2_patches -- <input.syx> [output-dir]
```

Reads a Rev2 Program Data `.syx` byte stream (`F0`…`F7` framing), decodes each
Program Data message, and writes two-layer patch JSON in the form of
[`noctum-protocol`](../noctum-protocol/README.md#json-form). Filenames follow the desktop
MIDI import convention (`F1-001-Name.json`, `U1`–`U4` for user banks).

With no `output-dir` it writes into the desktop app's patch library
(`~/Library/Application Support/Noctum/prophet-rev2/patches` on macOS): factory
banks under `Factory/Prophet-Rev2/Bank 1`–`Bank 4`, user banks under `Imports/`. A given
`output-dir` gets all files side by side.

### `retrieve_rev2_program`

```bash
cargo run --release -p noctum-tools --bin retrieve_rev2_program -- --list-ports

# Single stored program
cargo run --release -p noctum-tools --bin retrieve_rev2_program -- \
  --out-port "Prophet Rev2 MIDI Out" \
  --in-port "Prophet Rev2 MIDI In" \
  --bank 0 --program 1 \
  --output /tmp/patch-0-1.syx \
  --json /tmp/patch-0-1.json \
  --strict

# Bulk banks 0–3 (factory F1–F4), then byte-compare to the official file
cargo run --release -p noctum-tools --bin retrieve_rev2_program -- \
  --out-port "Prophet Rev2 MIDI Out" \
  --in-port "Prophet Rev2 MIDI In" \
  --banks 0-3 \
  --output /tmp/rev2-banks-0-3.syx \
  --compare reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx

# Offline byte compare (no MIDI)
cargo run --release -p noctum-tools --bin retrieve_rev2_program -- \
  --compare-only /tmp/rev2-banks-0-3.syx \
  reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx
```

Sends a Prophet Rev2 SysEx request (`0x05` stored program, or `0x06` edit buffer
with `--edit-buffer`), waits for the matching Program Data response, and writes
the raw SysEx. Optional `--json` decodes through the same schema as
`export_rev2_patches` (single-program mode only).

Bulk mode (`--banks <spec>` or `--all-banks`) loops Request Program Dump for
every program in each selected bank and concatenates Program Data messages into
one `.syx` file (same layout as Sequential’s factory dump). `--banks` accepts
`0`, `0,2,4`, `0-3`, or `0-3,6`. Default inter-request delay is 100 ms
(`--delay-ms`); expect roughly one minute per 128-program bank. Bulk mode
defaults to strict bank/program matching; pass `--no-strict` to skip unexpected
dumps instead of failing.

`--compare <ref.syx>` byte-compares `--output` to a reference after retrieve.
`--compare-only left.syx right.syx` compares two files with no MIDI. Exit status
is non-zero when files differ. Bank/program labels in the report come from each
SysEx header. Length mismatches are reported explicitly.

For single-program mode, unrelated Rev2 dumps on the bus are skipped by default;
pass `--strict` to fail on bank/program mismatch.

Set the Rev2 global **MIDI Sysex Cable** to include the port you use. Default
per-program timeout is 3000 ms (`--timeout-ms`).
