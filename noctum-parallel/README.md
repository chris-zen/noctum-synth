# noctum-parallel

Host-only (`std`) worker pool that runs an engine's render chains on several
threads. It implements `noctum_core::jobs::JobRunner`; any engine that
implements `noctum_core::jobs::PhasedEngine` (the Hesper engine with its
`render-phases` feature) renders with it.
*Layer: host library beside the layers. See the [workspace map](../docs/dev/src/sdk/workspace.md).*

```rust
use noctum_parallel::{ParallelEngine, PoolConfig};

let config = PoolConfig {
    worker_cpus: vec![2, 3],
    realtime_priority: Some(80),
    ..PoolConfig::with_threads(3)
};
let mut engine = ParallelEngine::new(engine, &config)?;
for report in engine.pool().reports() {
    // Log refused pinning or priority; the worker runs anyway.
}
engine.note_on(60, 0.8); // control calls deref to the engine
engine.process_interleaved(&mut buffer, 2);
```

The calling thread is the *conductor*: it plans, applies sequencer events and
runs the master stage, and takes steps like the workers. With `threads: 1` no
thread starts and every step runs on the caller, as the serial runner does. How it waits (spin, then park) and what it guarantees is in the
crate documentation (`cargo doc -p noctum-parallel --open`).

When the conductor is an audio callback on macOS, set `workgroup` to that of
the device's IO thread and call `follow_conductor` from the callback, so that
the workers run beside it. Without the workgroup two threads can be slower
than one there.

It names no instrument: it depends on `noctum-core` only. Its default feature
`standalone` picks a `noctum-core` build shape so the crate builds alone; a host
with its own shape turns default features off.

## Tests

```bash
cargo test --release -p noctum-parallel
```

Unit tests of the pool and a stress test with random chains, steps and times
(`tests/stress.rs`; `NOCTUM_STRESS_ROUNDS` sets its length).

The job board and the chain board, the only state the threads share, are
model-checked with [loom](https://docs.rs/loom) (a dev-dependency under `cfg(loom)` only):

```bash
RUSTFLAGS="--cfg loom" cargo test --release -p noctum-parallel --lib
```

The bit-identity gate is in `noctum-hesper`: the `parallel_*` tests of
`tests/render_golden.rs` and `tests/official_sysex_fixtures/render_golden.rs`
render every golden case on 1 to 4 threads with slice caps of 16, 32, 128
and 512 frames and check the serial checksums.

ThreadSanitizer runs in the aarch64 Linux container (`noctum-rpi-check`). The
container needs `--security-opt seccomp=unconfined` (TSan sets its address
space layout with `personality`, which Docker's seccomp profile blocks), and a
nightly whose TSan runtime starts on Docker's kernel (`nightly-2025-09-01`
does; the 2026-12 nightlies crash in TSan's init, even for hello world):

```bash
RUSTFLAGS=-Zsanitizer=thread cargo +nightly-2025-09-01 test -Zbuild-std \
  --target aarch64-unknown-linux-gnu --release -p noctum-parallel
```
