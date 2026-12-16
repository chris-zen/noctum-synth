# Hardware Platforms

Noctum runs on different hardware platforms, each with its own build
environment, toolchain, and flashing procedure. Instrument characteristics for
each model — voice count, sample rate, physical I/O — are documented in the
[Models](../products/overview.md) section.

## Platforms

| Platform | Model | Build system | Toolchain |
| --- | --- | --- | --- |
| Daisy Seed 1.1 | [Micro 6](../products/micro-6.md), [Micro 4](../products/micro-4.md), [Micro 1](../products/micro-1.md) | Cargo (Rust) | `thumbv7em-none-eabihf` |
| Raspberry Pi Zero 2 W | — (dropped as the Mini target: hard to source) | Buildroot + Docker | `aarch64-unknown-linux-gnu` |
| Orange Pi Zero 2W (1 GB) | [Mini](../products/mini.md) | Buildroot + Docker | `aarch64-unknown-linux-gnu` |
| Raspberry Pi 4 | [Pro Digital](../products/roadmap.md#pro-digital) | Buildroot + Docker | `aarch64-unknown-linux-gnu` |

## Shared architecture

Every platform runs the same instrument crate, `synth-prophet` (built on `synth-core`),
through the same control protocol — `ControlMessage`
events fed to `SynthEngine` from an audio interrupt or callback. The libraries
are `#![no_std]` and does not depend on platform timers, USB stacks, or audio
drivers. See the [SDK](../instruments/prophet-rev2/host-getting-started.md) for the host contract.

Platform-specific build and flashing guides:

- [Daisy Seed](daisy.md) — firmware build, feature flags, flashing, diagnostics, profiling
- [Raspberry Pi](rpi.md) — Buildroot images, deploy, DSP/factory benches
- [Orange Pi Zero 2W](orange-pi.md) — Buildroot images, SD flashing, USB SSH, console recovery
