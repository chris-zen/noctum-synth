# Control/render separation: performance comparison

Measured 2026-10-25. **Negative percentages mean less CPU time (faster).**
This compares the snapshot immediately before the requested/applied control
refactor against its implemented version, including focused invalidation,
`render_audio`, and sub-oscillator phase-increment reuse. The preceding research
extraction/API cleanup is present in both. Base commit: `e9d12f59`; both compared
versions include uncommitted work. This is a measurement report, not a new
optimization change.

## Method

- Desktop: macOS arm64 host, Rust 1.97.0, default Cargo release optimization,
  `wide-4`, BLEP and measured wavetable engines, 44.1 kHz. The existing
  `voice_block_perf` harness was identical for both versions, with 4,096 warmup
  samples followed by 200,000 timed samples per four-voice block/case. Seven
  paired repetitions per engine/divisor; baseline/current order alternated.
  Cases were grouped in a deterministically shuffled order. No builds ran during
  timed desktop measurements. Values below are ratios of per-version medians.
- Daisy Seed STM32H750, 480 MHz, 48 kHz, four voices, 32 stereo frames/block,
  Cortex-M7 release scheduling, fat LTO, one codegen unit, `fast-math`, `wide-4`,
  table BLEP, gain-limited filter, filter oversampling off. I-cache enabled.
  (Erratum, 2026-12-09: the original text said D-cache disabled. `bench-dsp`
  disables it, but `sdram.init` re-enables it before measuring, so these runs
  had the D-cache on, like the firmware.) Each case
  warms 128 blocks and measures 512 uninstrumented blocks. Three repetitions
  per case/divisor; medians of the three average-cycle measurements are compared.
- Primary Daisy results compile **all core profiling hooks out**, rather than
  merely passing an unprofiled context. Supplemental results retain the standard
  profiling-enabled build. No live audio interrupts/USB workload are running in
  this isolated DSP benchmark; these numbers describe engine work, not total
  production callback overhead.
- Before/after use identical harnesses and dependency versions. Baseline builds
  use separate target directories, and executable identities were checked.
  Benchmark images execute in SRAM through ST-Link, leaving persistent firmware
  unchanged. The board is reset after measurement.
- Desktop run-to-run spreads are generally several percent (one case about
  16%); sub-2% shifts should be treated cautiously. Daisy repetitions are much
  tighter. No CPU affinity or OS thermal controls were imposed on the host.

## Desktop: change in ns per sample / four-voice block

### BLEP

| Case | Divisor 1 | Divisor 2 | Divisor 4 |
| --- | ---: | ---: | ---: |
| neutral_filter | -0.10% | -2.59% | -3.77% |
| active_filter | -0.54% | -4.02% | -3.75% |
| modulation_heavy | +0.42% | -4.08% | -6.35% |
| self_oscillation | +1.96% | -0.41% | +0.25% |

### Measured wavetable

| Case | Divisor 1 | Divisor 2 | Divisor 4 |
| --- | ---: | ---: | ---: |
| neutral_filter | -0.04% | -1.49% | -2.33% |
| active_filter | -0.77% | -0.18% | -1.42% |
| modulation_heavy | +0.96% | -1.87% | -0.52% |
| self_oscillation | +0.55% | -0.10% | -0.44% |

Divisor 1 has no persuasive general desktop improvement. At divisors 2/4,
BLEP modulation-heavy work improves about 4.1%/6.4%; measured-wavetable changes
are smaller. The self-oscillation case is dominated by filter cost and changes
little. Individual small host shifts are within observed run variability.

## Daisy production build: change in cycles per 32-frame block

| Case | Divisor 1 | Divisor 2 | Divisor 4 |
| --- | ---: | ---: | ---: |
| four-note-osc1-saw | -0.12% | -3.33% | -5.44% |
| four-note-osc1-triangle | -0.77% | -4.87% | -8.13% |
| four-note-osc1-pulse-pwm | +2.38% | -1.74% | -4.99% |
| four-note-dual-oscillator | -0.12% | -3.35% | -5.45% |
| four-note-sub-noise-slop | +1.20% | -3.00% | -6.81% |
| U1-001-four-notes | +3.06% | +1.20% | -1.17% |

Static saw/dual-oscillator work is essentially unchanged at divisor 1, while
PWM, sub/noise/slop, and the factory patch regress by about 1.2–3.1%. Divisor 2
improves the five simpler cases by 1.7–4.9%, but the factory patch remains 1.2%
slower. Divisor 4 improves every tested case by 1.2–8.1%.

### Absolute Daisy timing and deadline

The 48 kHz / 32-frame budget is **320,000 cycles**. Rows are median average
cycles; worst-case cycles are the maximum across all three runs.

| Case | Divisor | Before avg | After avg | After worst | After avg budget | Raw overruns, before / after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| four-note-osc1-saw | 1 | 132,314 | 132,155 | 133,859 | 41.3% | 0 / 0 |
| four-note-osc1-saw | 2 | 103,419 | 99,976 | 101,455 | 31.2% | 0 / 0 |
| four-note-osc1-saw | 4 | 87,465 | 82,703 | 84,195 | 25.8% | 0 / 0 |
| four-note-osc1-triangle | 1 | 142,565 | 141,472 | 142,851 | 44.2% | 0 / 0 |
| four-note-osc1-triangle | 2 | 113,645 | 108,110 | 109,879 | 33.8% | 0 / 0 |
| four-note-osc1-triangle | 4 | 97,779 | 89,828 | 91,193 | 28.1% | 0 / 0 |
| four-note-osc1-pulse-pwm | 1 | 145,991 | 149,467 | 151,629 | 46.7% | 0 / 0 |
| four-note-osc1-pulse-pwm | 2 | 109,772 | 107,860 | 109,639 | 33.7% | 0 / 0 |
| four-note-osc1-pulse-pwm | 4 | 89,898 | 85,411 | 86,787 | 26.7% | 0 / 0 |
| four-note-dual-oscillator | 1 | 132,306 | 132,153 | 133,655 | 41.3% | 0 / 0 |
| four-note-dual-oscillator | 2 | 103,418 | 99,950 | 101,469 | 31.2% | 0 / 0 |
| four-note-dual-oscillator | 4 | 87,448 | 82,682 | 84,081 | 25.8% | 0 / 0 |
| four-note-sub-noise-slop | 1 | 172,772 | 174,853 | 177,631 | 54.6% | 0 / 0 |
| four-note-sub-noise-slop | 2 | 142,915 | 138,633 | 141,071 | 43.3% | 0 / 0 |
| four-note-sub-noise-slop | 4 | 126,526 | 117,911 | 120,147 | 36.8% | 0 / 0 |
| U1-001-four-notes | 1 | 332,918 | 343,095 | 345,961 | 107.2% | 1536 / 1536 |
| U1-001-four-notes | 2 | 236,509 | 239,352 | 242,405 | 74.8% | 0 / 0 |
| U1-001-four-notes | 4 | 183,839 | 181,686 | 184,411 | 56.8% | 0 / 0 |

The U1-001 patch misses the deadline in every measured divisor-1 block in
both versions (1,536/1,536 blocks). It meets the deadline at divisors 2 and 4.
All other tested cases meet the deadline at all three divisors.

## Profiling-enabled Daisy build: supplemental comparison

These are still uninstrumented render calls, but compiled with profiling
support. Extra control boundaries in the refactor change this build's overhead;
it must not be substituted for the production-mode comparison above.

| Case | Divisor 1 | Divisor 2 | Divisor 4 |
| --- | ---: | ---: | ---: |
| four-note-osc1-saw | +4.53% | +0.97% | -2.04% |
| four-note-osc1-triangle | +2.31% | -1.35% | -4.48% |
| four-note-osc1-pulse-pwm | +8.71% | +4.04% | -1.03% |
| four-note-dual-oscillator | +4.49% | +0.89% | -2.15% |
| four-note-sub-noise-slop | +1.52% | -2.21% | -5.18% |
| U1-001-four-notes | +2.39% | +0.58% | -1.18% |

## Interpretation

The refactor is not a universal speedup. It pays extra control bookkeeping
when every sample is a tick; savings from held mixer/shape preparation are
more visible when updates are divided. This interpretation is consistent with
the measured pattern, but the runs do not isolate individual costs. Dynamic
PWM and the heavy factory patch at divisor 1 are the clearest Daisy targets
for a later optimization pass. No DSP optimization was made during this test.

## Reproduction and artifacts

The desktop harness remains `synth-tools/src/bin/voice_block_perf.rs`:

```bash
cargo run --release -p synth-tools --bin voice_block_perf -- 1 blep
cargo run --release -p synth-tools --bin voice_block_perf -- 2 blep
cargo run --release -p synth-tools --bin voice_block_perf -- 4 blep
# Repeat with wavetable as the second argument.
```

For baseline measurement, build the same harness against the pre-control-refactor
snapshot in a separate target directory. The temporary compact Daisy harness
is archived alongside this report. It uses the existing bench-dsp configuration
helpers, loops divisors 1/2/4 and three repeats, and reports the same raw timing
statistics. For the production-mode run, its required Cargo feature was changed
temporarily from `audio-profiling` to `diagnostics`; the profiler support module
was included locally and the second measurement pass used ordinary
`process_interleaved`, so `synth-core/profiling` was absent. Firmware source and
manifest were restored after measurement.

- [Median summary with absolute values and ranges](control-render-performance-2026-10-25.csv)
- [All raw desktop and Daisy observations](control-render-performance-2026-10-25-raw.csv)
- [Exact temporary production-mode Daisy harness](control-render-performance-2026-10-25-daisy-bench.rs.txt)

Executable SHA-256 identities:

```text
f0d04154c61b07408bb662facced1a5c3248170e2dfb9494b15734890e8fe56b  baseline-desktop
17751f08a549c52a1e80a5040ca7159ee867aca5af2dfe6a29c36966df7db685  current-desktop
298ec21453379c9ce630660fc35dbba9de93e5b1727a94084d9ce81a26f6e039  baseline-daisy.elf
7dc66fe8ee8d34a6d98752f5eeeb1ee842ed34f6765323f8806ef5cfea384ad2  current-daisy.elf
333c98be2484e101bd0ca32012f529966e1044267b452e87265b767d3f9d8930  baseline-daisy-production.elf
442e60b75890448e71fdf5664ac4840aaffe178b2e5e7e9d722bff0eaac80f33  current-daisy-production.elf
```
