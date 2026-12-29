# Phased Rendering

An engine renders a period either per sample on one thread, or in phases whose
expensive part a host can spread over several threads. This chapter is the API
for doing the latter. How Hesper's engine cuts a period is described in
[Rendering a period](../instruments/hesper/engine-architecture.md#rendering-a-period).

## The parts

| Part | Where | Role |
| --- | --- | --- |
| `Chain` | `noctum_core::jobs` | Steps that must run in order, such as one voice block over successive slices |
| `ChainPlan` | `noctum_core::jobs` | What a chain's next step waits for |
| `JobRunner` | `noctum_core::jobs` | Runs every step of every chain |
| `SerialJobs` | `noctum_core::jobs` | The runner that uses only the calling thread |
| `PhasedEngine` | `noctum_core::jobs` | An engine that renders through a `JobRunner` |
| `WorkerPool`, `PoolConfig` | `noctum_parallel` | A runner with pinned, real-time worker threads |
| `ParallelEngine` | `noctum_parallel` | A `PhasedEngine` together with its pool |

`noctum-core` and the instrument crates stay `no_std` and own no thread.
`noctum-parallel` is `std` only and names no instrument.

## Using it from a host

Hesper's engine is a `PhasedEngine` when `noctum-hesper` is built with
`render-phases` (a default feature).

```rust,ignore
use noctum_parallel::{ParallelEngine, PoolConfig};

let config = PoolConfig {
    worker_cpus: vec![2, 3],
    realtime_priority: Some(80),
    ..PoolConfig::with_threads(3)
};
let mut engine = ParallelEngine::new(engine, &config)?;

// Control calls go to the engine, on this thread, while the workers wait.
engine.note_on(60, 1.0);
// Renders with the pool.
engine.process_interleaved(&mut buffer, 2);
```

- The calling thread is the *conductor* and is one of the `threads`. Pin it and
  give it its priority yourself; the pool sets up only its workers. Give the
  workers the conductor's priority and their own cores.
- `threads: 1` starts no thread.
- A thread that waits spins for `PoolConfig::spin` (50 µs by default), then
  gives the core away.
- `WorkerPool` reports how each worker was set up and its busy and waiting time.
- Rendering allocates nothing and takes no lock.

The Mini's choice of cores and priorities is in
[`hardware/rpi/firmware/src/audio_threads.rs`](https://github.com/chris-zen/noctum-synth/blob/main/hardware/rpi/firmware/src/audio_threads.rs).

## The guarantee

The output does not depend on the runner, the thread count or the slice length:
it is bit-identical to the serial render, sequencer events included. The
`parallel_*` tests in `noctum-hesper/tests` check it against the serial golden
checksums. Run them with `--release`; `NOCTUM_PARALLEL_GATE=full` runs every
combination of threads and slice lengths.

## Making an engine phased

Implement `PhasedEngine::process_interleaved_with_jobs`:

1. On the calling thread, do what reads or changes shared state: run
   sequencers ahead, and apply their events at the start of a segment.
2. Build one `Chain` for each independent piece of state (a voice block, a
   layer's effects) and a `ChainPlan` that says what each step waits for.
3. Call `runner.run_chains(chains, &plan, ctx)`.
4. Sum and finish on the calling thread, in a fixed order, so that the float
   results do not depend on which thread ran what.

Rules that keep it correct:

- Every `step` raises `progress`, and the plan always leaves some chain able to
  go on until all are at `end`.
- Chains may share memory only where `needs` orders the write before the read.
  That is why `JobRunner` is an `unsafe` trait.
- A step runs with its thread's own `RenderContext`; set the control clock in
  the step. Worker contexts are unprofiled, so stage timings come from a serial
  render.
