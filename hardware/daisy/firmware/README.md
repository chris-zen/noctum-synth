# Noctum Micro firmware

Hardware firmware for Daisy Seed 1.1. Package name: `noctum-micro`.

- Instrument specs: [Micro 6](../../../docs/src/products/micro-6.md),
  [Micro 4](../../../docs/src/products/micro-4.md),
  [Micro 1](../../../docs/src/products/micro-1.md)
- Build, flash, feature flags, diagnostics, and profiling: see the
  [Daisy Seed](../../../docs/src/platforms/daisy.md) hardware guide

Timing boundaries, profiler counters, benchmark modes, and comparison commands:
[Performance measurement guide](PERFORMANCE.md). Read this before performance work.

Model feature sets: [Makefile](../Makefile). Filter defaults: [`src/model.rs`](src/model.rs).

| Piece | Location |
| --- | --- |
| On-target factory-bank layout + flash | [`tools-micro/`](tools-micro) |
| Host compress | [`tools-host/`](tools-host) |
| Factory bench | `bench-factory-banks` → `make bench-factory-banks-micro-*` / `bench-factory-banks-pass-*` |
