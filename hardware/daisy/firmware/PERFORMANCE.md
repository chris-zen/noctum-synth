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
`NOCTUM_BENCH_ONLY=Saw,Modal,sdram+fx` (compile-time) runs only the cases that
have all of those words: an exciter, a resonator, a place, `setting`, or `effect`
and `none`, `delay`, `reverb` or `both`. Each case ends with a `hash` of all that it
rendered: when it is the same before and after a change, so is the sound on the
board, to the last bit. The pattern's cases have a `pattern_hash` of their own. If one case differs, run it again before looking for the reason in the
code: the SDRAM of the board that was measured flips a bit [now and then](#bit-errors-in-sdram).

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

`make -C hardware/daisy self-test-chimera`, 2026-12-27, Daisy Seed 1.1, with the
screen drawing. Whole block of the audio task: queue, engine with effects, copy to
the codec, USB audio and screen, with interrupts above it. The budget is 320,000 cycles, of
which the task is to take 256,000 at most (`MOST_CYCLES`): 8,000 a sample. Before
and after the optimisation of the same day (step H3):

| | Average | Slowest block | Slowest block before |
| --- | --- | --- | --- |
| Factory patches, the lightest (Rubber Bass) | 9% | 15% | 21% |
| Factory patches, the heaviest (Glass Steps) | 24% | 38% | 54% |
| 20,000 MIDI messages in 650 ms | 23% | 33% | 41% |
| The same under an arpeggio, in 550 ms | 43% | 49% | not tested |
| 150 saves under Glass Steps, the last eight with an erase of 300 ms | 27% | 44% | 68% |
| Two program changes among 192 notes and knobs at once, after 4 s of Rubber Bass | 28% | 68% | 95% |
| A new program every 20 ms, all ten knobs jumping every 5 ms, a note each time | 36% | 67% | 89% |
| Every view and tab under Glass Steps, 770 frames | 22% | 62% | 79% |

No block was late, before or after. The slowest of all took 218,299 cycles, or 6,822 a
sample, in four runs; before it was 303,650. The self-test fails when one takes more than
`MOST_CYCLES`.

What rendering alone takes, by `bench-chimera-micro-1`
([all cases](../../../synth-chimera/README.md#cost-on-the-daisy)):

| Cycles a sample, slowest block | Before | After |
| --- | --- | --- |
| Voice alone, both engines changing | 6,256 | 4,746 |
| With both effects | 7,881 | 5,828 |
| ... and their knobs moving | 8,271 | 6,315 |
| ... and the engines at their dearest settings, the worst there is | 8,874 | 6,906 |
| The same with the arpeggiator on: voice alone, knobs moving, dearest settings | not measured | 4,809, 6,402, 6,780 |
| Both effects, their knobs still | 1,867 | 1,409 |
| ... moving | 2,101 | 1,631 |
| Exciter alone: noise, saw, mallet | 679, 1,097, 883 | 570, 765, 657 |
| Exciter alone: FM, wavetable, additive | 951, 1,059, 1,043 | 740, 838, 875 |
| ... with every route and four notes in each block, the same three | 1,034, 1,146, 1,207 | 825, 924, 1,032 |
| Resonator adds: modal | 3,288 | 2,410 |
| Resonator adds: string, filter, comb, tube | 957, 639, 1,322, 1,302 | 830, 483, 1,079, 1,089 |

A step of the arpeggiator had the voice compute its coefficients a second time when it fell
within a block. While engines and knobs changed, that took rendering to 8,498 cycles a
sample on the board, over the 8,000. So steps now fall on the start of a control
period, up to 0.7 ms early, and cost no more than any other note.

A block takes events for 11,000 cycles at most and one more, and a program change only as
its first; events that do not fit wait for the next block. The rest of the 256,000,
`WORST_RENDER_CYCLES` in [`chimera/audio.rs`](src/chimera/audio.rs), is for the
dearest rendering and the copies. Set it anew by the bench and the self-test when an
engine becomes dearer. A
budget from what recent blocks took, as the Rev2 firmware has it, let the bursts run
to 113%: after a light program it does not see that this very block will be dearer.

**With a USB cable**, playing `micro-stress` into it while it streams its audio: 57%
at most (183,199 cycles), at changes between six factory programs with a note after each,
and 45% in floods, with an arpeggio or without. No block was late. Programs that change
every 20 ms while all knobs jump were timed only without the cable: the 67% above. The flood
under an arpeggio made blocks of up to 313%
until it was fixed on the same day: keys that went down and up within one block each
left the arpeggiator a step, and it played all of them at once with the next key. The
self-test had no such flood, and has it now.

What made it faster, with the same output to the last bit:

- Exciter, resonator, delay and reverb render up to 32 samples each before the next
  part, instead of one sample through all of them. Their state stays in registers.
- The modal resonator keeps what depends on Structure and Strike alone while they
  stand still, and raises one base to many powers with one logarithm.
- The reverb reads and writes the pieces of its lines without a test per sample of
  where the ring ends.
- `expf`, `expm1f`, `atanf` and `atan2f` of `libm` run from ITCM in Chimera's
  builds ([`build.rs`](build.rs)), and so do the modulation and the mallet's macros.
  `make layout-chimera` now lists only panics outside.

Tried without a gain: the state of two samples of the additive exciter side by side,
and no buffer for the fading note's drive. The effects' block functions in ITCM do not fit: 4.5 kB too
much.

**With the factory sequences** (2026-12-28) the self-test also plays each of them and
changes programs while they run. On the board, all 33 are in time: 213,798 cycles a
block at worst. The bursts are not. To "Mallet/Temple Bell" and the two programs after
it they take up to 268,515 cycles (8,391 a sample), over the 256,000, with no block
late. The commit before the sequences (75c2b643) already failed the same check, at
262,800; the sequences add some 4,000 to 9,000 cycles to a burst. The dearest case of
`bench-chimera`, with a full pattern, takes 236,224 cycles, so `WORST_RENDER_CYCLES`
is 245,000 and a block takes events for 11,000.

The image is now about 472 KiB with its ITCM and D2 code, of the 512 KiB that the
probe loads, and the self-test's leaves about 1 KB.

The table below is from 2026-12-27:

| Memory | Used |
| --- | --- |
| AXI SRAM, code and tables | 363 kB with the ITCM code's copy, of 512 KiB; 87 kB of it the wavetables |
| ITCM | 60 KiB of 64 KiB |
| DTCM, statics | 31 kB of 128 KiB, 13 kB of it the player with the engine |
| Stack, the rest of DTCM | 43 kB of 98 kB at start, 9 kB while playing: 57% stays free |
| SDRAM | 514 kB of 64 MiB for delays, about 30 kB for user patches |

The stack's peak is building the engine, before audio starts.

The voice's 53 kB of delay memory was also tried in DTCM. Factory patches
changed by 3% at most either way and the slowest blocks not at all, so it stays in SDRAM.

### Bit errors in SDRAM

Found on 2026-12-27 by the hashes of `bench-chimera`: in two runs of the same binary one
case of 145 had another hash, not the same case each time. A test with no synth in it,
which writes and reads rings in SDRAM as fast as it can, found a wrong word twice in 22
minutes, with bit 22 or bits 22 and 23 wrong, and still wrong when read again. So this
board does it without the engine.

A test that repeats 6 s of Chimera had a sample that differed in five of its repeats in
27 minutes, by 0.00024 or less where each began. The code from before step H3 had none in
27 minutes. That the SDRAM is the cause there too is likely but not shown, and the
present code, which writes in runs, seems to meet it more often. On the host the same code
always gives the same output, with old memory full of NaN too.

The SDRAM then ran at 120 MHz, half of the bus clock. At 100 MHz the test without a synth
found nothing in 2 h 26 min, against 6 wrong words in 30 minutes at 120 MHz right after.
libDaisy also runs it at 100 MHz, so `embassy-daisy/src/clocks.rs` now does, for all
firmware. The benchmarks have not been rerun at this clock: timings in this guide were
taken at 120 MHz.
