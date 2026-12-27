# DSP performance measurement

Read this before measuring DSP performance or interpreting a regression. Production
block timing and detailed stage profiling answer different questions and require
separate builds. Passing an unprofiled `RenderContext` in a profiling-enabled build
does **not** reproduce production code generation.

## What runs, when, and where the counters live

| Measurement | Enabled by | Timed scope | Counter owner / reporting |
| --- | --- | --- | --- |
| Live audio-task work | Always | After successful DMA transfer: patch/control handling, engine rendering, feedback, output copy, USB enqueue | Two DWT reads per block; elapsed value feeds `AdaptiveControlBudget` regardless of diagnostics |
| Live `PERF` statistics | Firmware `diagnostics` | Same audio-task work interval | Audio-task-local `PerfMonitor`: count, total, max, overruns, histogram; resets every 1,500 blocks; queues a warning only if window maximum reaches 85% of budget |
| Live stage profile | Firmware `audio-profiling` (also enables `diagnostics` and core `profiling`) | Explicit stage boundaries inside audio-task work | Audio-task-local `AudioProfiler`; snapshots queued every 1,500 blocks and accumulators reset |
| Standalone `bench-dsp` raw timing | Default benchmark build | One `process_interleaved` call per block; stress cases also include control work | Case-local `RawTiming`: count, total, max, overruns, histogram; reported after the measured loop |
| Standalone stage profile | `bench-dsp` with `audio-profiling` | A second pass using `process_interleaved_profiled` | Case-local `AudioProfiler`; snapshot after 512 blocks; separate from raw statistics |
| Desktop `voice_block_perf` | Host tool, core profiling must be off | Repeated `VoiceBlock` renders | Local `Instant` interval; 4,096 warmup samples, then 200,000 timed samples per case |

The live timer excludes DMA waiting, the initial startup render, and previous-window
profile report enqueueing. `PerfMonitor::observe` and its event enqueue occur after
the end read. Actual diagnostic log formatting/transmission runs in the diagnostics
task. With `diagnostics` off, `PerfMonitor` is a zero-sized no-op; the outer DWT timer
still runs because adaptive control scheduling needs it. Logs mark this interval
`scope=audio_task_work`. It includes more than engine rendering.

`AudioProfiler` stores fixed arrays indexed by `RenderStage`: start cycles, current
block stage cycles, accumulated stage cycles, and worst-block stage cycles, plus
whole-block totals/max/count/overruns. These are ordinary fields of a borrowed,
task-local object, not global counters and not fields of each oscillator.
`begin_block` clears current-block counters; `end_block` accumulates them. The live
profile interval starts just inside the work timer and ends just before it.

## What “stage hooks” means

These are manually placed pairs of `profiler_begin!(ctx, RenderStage::...)` and
`profiler_end!(ctx, RenderStage::...)` in rendering code. They are not sampling,
callbacks for changing sound, or a separate scheduler. The call chain is:

```text
rendering code → begin/end macro → RenderContext.begin/end
              → borrowed RenderProfiler → AudioProfiler DWT reads + array updates
```

`RenderContext` always carries the control clock. With core `profiling` enabled it
also carries an optional profiler reference. A context with no profiler skips
recording, but may retain checks and change generated code. Without the feature,
the profiling fields and macro calls are compiled out. The public
`synth_core::profiling::PROFILING_ENABLED` constant reports the actual core build.

Stages can nest: oscillator control/waveform/mix are included in oscillator time,
and other parent/child stages overlap too. **Do not sum all stage numbers.** Parent
times include instrumentation around their children. Stage timings help locate
costs; they are not authoritative production totals. Subtracting a fixed hook cost
cannot reliably undo altered inlining, register pressure, or instruction layout.

## Benchmark commands and output

From the repository root, use the model targets so feature choices are explicit:

```sh
make -C hardware/daisy bench-dsp-micro-4 BENCH_CONTROL_DIVISOR=1
make -C hardware/daisy bench-dsp-micro-4 BENCH_CONTROL_DIVISOR=2
make -C hardware/daisy bench-dsp-micro-4 BENCH_CONTROL_DIVISOR=4

# Separate diagnostic build, including the stage pass:
make -C hardware/daisy bench-dsp-profile-micro-4 BENCH_CONTROL_DIVISOR=2
```

`make -C hardware/daisy bench-chimera-micro-1` times the
[Chimera](../../../synth-chimera) engine, in cycles per sample, with its delay
memory in SDRAM: with its delay and reverb off, then on, then with the settings
of every engine turned up too; and each effect and each setting by itself.

`micro-1` targets are also available. These commands run the ELF on the connected
board using the configured runner. For direct Cargo use, from `hardware/daisy/`:

```sh
NOCTUM_BENCH_CONTROL_DIVISOR=2 cargo run --release -p noctum-micro --bin bench-dsp
NOCTUM_BENCH_CONTROL_DIVISOR=2 cargo run --release -p noctum-micro --bin bench-dsp --features audio-profiling
```

`NOCTUM_BENCH_ONLY=effects` (compile-time) runs only the effect sweep: a
four-saw-note baseline with effects off (`fx-sweep-off`), each effect type on the
same patch, and three cases with LFO 1 on FX Param 1. An effect's cost is its
`raw_avg` minus the baseline's.

`NOCTUM_BENCH_ONLY=effects-alone` times one layer's effect section without voices:
a fixed test signal through `EffectsState` at the DSP rate and the build's control
divisor, with its memory in SDRAM as in the firmware. It prints `cycles_per_sample`
for each effect, for each reverb algorithm the build has (add the `reverb-all`
feature to the model's list to time them all, with the convolution at several
memory sizes), for `fx-alone-off` (effect disabled, the loop's own cost) and for
five cases whose FX Param 1 is modulated. Differences of a few cycles per sample
show up here; in the full-engine sweep the voices' layout noise (about +-250 cycles
per DSP sample) hides them.

`NOCTUM_BENCH_ICACHE=off` (compile-time as well, default on) leaves the instruction
cache disabled and prints `icache=false` in the banner. Use it for the
layout-independent cost of the code: with the cache on, which cache sets the hot code
maps to moves averages by about +-3 to 5 % between equivalent images.

The divisor is a compile-time environment input tracked by Cargo; unset or empty
means the model's production default, `model::CONTROL_DIVISOR` (8 on Micro 4, 2 on
Micro 1, as the firmware runs). Invalid values fail at startup. It applies to all scenarios, including stress
cases. It is not a live firmware setting. Model defaults differ: Micro 4 uses
half-rate DSP; Micro 1 uses full-rate DSP. Control rate is **internal DSP rate /
divisor**, not necessarily output rate / divisor.

The startup banner records build mode, actual compiled profiling state, output/DSP/
control rates, voice capacity, frames, warmup/measured block counts, cycle budget,
and cache configuration. The cache state is printed after SDRAM bring-up
(`DSP benchmark caches icache=… dcache=…`), because `sdram.init` installs the
MPU regions and re-enables the D-cache just as the firmware does: both run with
the D-cache on. Each raw result also records mode, divisor, voices, and
scope. Normal cases use `scope=engine`; stress cases use
`scope=controls_and_engine`. Voice count is a snapshot, not a guarantee that every
voice remains active throughout a release tail.

The engine's per-sample code runs from ITCM (see
[the memory layout](../../../docs/src/platforms/daisy.md#memory-layout)). A new
per-sample function needs `#[audio_rate]` to get there: if a result shifts, run
`make layout-<profile>`.

Normal cases warm up 128 blocks and measure 512 blocks with two outer DWT reads
per block; statistics and logging occur outside that interval. The optional stage
pass follows the raw pass on the same evolving engine, rather than resetting its
phase/envelopes. Stress cases measure their control operations and rendering
together and retain their own workload setup. No standalone case measures live
DMA/SAI/USB/executor work.

- `build=production profiling_hooks=false`: use raw results for performance comparisons.
- `build=profiling-enabled profiling_hooks=true`: diagnostic executable; even its
  `raw_*` results contain any effects of compiled profiling support. Its additional
  `profiled` results contain active hooks as well.

`bench-dsp` asserts that the firmware profiling feature matches the actual core
feature, catching accidental feature unification. `voice_block_perf` refuses to
run with core profiling enabled. The older factory-bank benchmark still requires
`audio-profiling`; its raw pass is therefore from a profiling-enabled build.

Raw p95/p99 values are upper boundaries of histogram buckets (128 bins spanning
125% of the deadline), not exact observed samples. They can exceed `raw_max` due
to rounding, and saturation limits estimates above that range. Use exact average,
max, and overrun count alongside those estimates. At 480 MHz, 48 kHz output, and
32 frames, the block budget is 320,000 cycles; do not infer a different budget
from the half-rate internal DSP setting.

Desktop timing is a different scope and platform:

```sh
cargo run --release -p synth-tools --bin voice_block_perf -- 2 analog-rev2
cargo run --release -p synth-tools --bin voice_block_perf -- 2 measured-rev2
```

It reports its build/scope and warmup configuration. It does not measure the full
engine, the audio callback, or Daisy control draining.

## Comparing changes without misleading results

1. Use release builds with profiling compiled out for both revisions. Match model,
   math/filter/oscillator/downsampling features, rates, block size, divisor, voice
   count, caches, patch, notes, and warmup. Save the startup banner with the results.
2. Use separate target directories for separate source checkouts and retain the
   exact ELFs/binaries or hashes. During the October comparison a shared target
   directory reused an unexpected executable; discard such runs rather than
   guessing which revision ran.
3. Alternate baseline/current order and repeat. Compare medians and spread, not a
   single run. Desktop differences of a few percent may be noise. Record overruns
   as well as averages and maxima.
4. Run a separate profiling build only to locate the work responsible. Do not
   compare a production baseline to a profiling-enabled candidate or combine
   overlapping stage totals. Confirm an optimization again in production mode.
5. To investigate control-update cost, time batches with stable parameters, a
   single dirty parameter group, and modulation changing each control tick. Keep
   timers outside the batch; per-sample timing can dominate the work of interest.

Archive reports, raw observations, configuration, revision identifiers, and any
nonstandard harness under a dated `bench/` directory. The existing
[`bench/2026-10-25-18-00`](../../../bench/2026-10-25-18-00) contains the oscillator
control/render comparison; its profiling and production runs are distinguished.

## Source map for future sessions

- [`audio.rs`](src/audio.rs): live work timer, adaptive scheduling, profiler lifetime.
- [`diagnostics.rs`](src/diagnostics.rs): `PerfMonitor`, threshold, histogram, log queue.
- [`profiling.rs`](src/profiling.rs): DWT-backed `AudioProfiler`, snapshots and arrays.
- [`synth-core/src/profiling.rs`](../../../synth-core/src/profiling.rs): stage enum,
  `RenderProfiler`, `RenderContext`, compile-time macro behavior.
- [`bench-dsp.rs`](src/bin/bench-dsp.rs): scenarios, raw timers, optional stage pass.
- [`Makefile`](../Makefile) and [`Cargo.toml`](Cargo.toml): model/feature selection.
- [`voice_block_perf.rs`](../../../synth-tools/src/bin/voice_block_perf.rs): host scope.

When changing timing boundaries, feature gates, reporting intervals, or benchmark
commands, update this guide and keep the discovery links in root `AGENTS.md`, the
firmware README, and the Daisy hardware guide intact.

## Chimera firmware

`make -C hardware/daisy self-test-chimera`, 2026-12-26, Daisy Seed 1.1. Whole
block of the audio task: queue, engine with effects, copy to the codec and USB
audio, with interrupts above it. The budget is 320,000 cycles. Each factory patch
plays a note and then three keys with wheel, pressure and bend.

| | Average | Slowest block |
| --- | --- | --- |
| Idle | 1.0% | 1.2% |
| Factory patches, the lightest (Rubber Bass) | 11% | 21% |
| Factory patches, the heaviest (Glass Steps, Bowed Glass) | 34% | 54% |
| 20,000 MIDI messages in 369 ms | 39% | 48% |
| 150 saves in 3.1 s under Glass Steps, the last eight with an erase of 300 ms | 36% | 66% |
| Two program changes among 192 notes and knobs at once, after 4 s of Rubber Bass | 38% | 89% |
| A new program every 20 ms, all ten knobs jumping every 5 ms, a note each time | 48% | 95% |

No block was late. The last row is the limit to watch: 17,000 cycles are left.

A block takes events for 20,000 cycles at most and one more, and a program change only as
its first; events that do not fit wait for the next block. It was 45,000 when the
table was measured, so a flood of messages takes longer now. What is left, 300,000
cycles, is for the dearest rendering and the copies to codec and USB. A
budget from what recent blocks took, as the Rev2 firmware has it, let the bursts run
to 113%: after a light program it does not see that this very block will be dearer.

**With the screen**, 2026-12-27, the same test on a build with the `screen`
feature: the factory patches average 12% to 35% and are at most 54% in their
slowest block, saving 67%, the new-program test 81% and the bursts 93%. A walk
through every view and tab under Glass Steps, drawing 748 frames, averages 31% and
is at most 79%. No block was late. The stack peak was 39.7 kB of 99.8 kB at
start-up and 8.8 kB while playing.

The times of the table above are from before the engines had settings of their own. Those take the
dearest rendering from 8,148 cycles a sample to an estimated 9,200 at the very most
([estimate](../../../synth-chimera/README.md#cost-on-the-daisy)), which is
294,000 a block. Run `bench-chimera-micro-1` and the self-test again, and set
`WORST_RENDER_CYCLES` in [`chimera/audio.rs`](src/chimera/audio.rs) by what they say.

| Memory | Used |
| --- | --- |
| AXI SRAM, code and tables | 330 kB with the ITCM code's copy, of 512 KiB; 87 kB of it the wavetables |
| ITCM | 56 KiB of 64 KiB |
| DTCM, statics | 25 kB of 128 KiB, 12 kB of it the engine |
| Stack, the rest of DTCM | 39 kB of 105 kB at start, 6.7 kB while playing |
| SDRAM | 514 kB of 64 MiB for delays, about 30 kB for user patches |

The stack's peak is building the engine, before audio starts.

The voice's 53 kB of delay memory was also tried in DTCM. Factory patches
changed by 3% at most either way and the slowest blocks not at all, so it stays in SDRAM.
