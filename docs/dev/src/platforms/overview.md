# Hardware Platforms

Noctum runs on different hardware platforms, each with its own build
environment, toolchain, and flashing procedure. Instrument characteristics for
each model — voice count, sample rate, physical I/O — are documented in the
[Models](../../guide/products/overview.html) section.

## Platforms

| Platform | Model | Build system | Toolchain |
| --- | --- | --- | --- |
| Daisy Seed 1.1 | [Micro 6](../../guide/products/micro-6.html), [Micro 4](../../guide/products/micro-4.html), [Micro 1](../../guide/products/micro-1.html) | Cargo (Rust) | `thumbv7em-none-eabihf` |
| Orange Pi Zero 2W (1 GB) | [Mini](../../guide/products/mini.html) | Buildroot + Docker | `aarch64-unknown-linux-gnu` |
| Raspberry Pi 4 | Development only | Buildroot + Docker | `aarch64-unknown-linux-gnu` |

## Shared architecture

Every platform runs the instrument crates (`noctum-hesper`, `noctum-selkie`, built on
`noctum-core`) through the same control protocol — `ControlMessage`
events fed to `Synth` from an audio interrupt or callback. The libraries
are `#![no_std]` and do not depend on platform timers, USB stacks, or audio
drivers. See [Embedding Hesper](../instruments/hesper/host-getting-started.md) for the host contract.

Platform-specific build and flashing guides:

- [Daisy Seed](daisy.md) — firmware build, feature flags, flashing, diagnostics, profiling
- [Raspberry Pi](rpi.md) — Buildroot images, deploy, DSP/factory benches
- [Orange Pi Zero 2W](orange-pi.md) — Buildroot images, SD flashing, USB SSH, console recovery
