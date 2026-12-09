# Hardware

This directory contains the hardware implementation of Noctum. It is
intentionally outside the root Rust workspace: each hardware platform owns its
own firmware toolchain, build configuration, and release process.

## Layout

- `daisy/` contains the first supported hardware platform (Micro models).
- `rpi/` contains the Raspberry Pi Buildroot images and the `synth-rpi` userspace firmware (Mini and Pro Digital).

Future platforms should be added as siblings of these. The firmware crates build on `synth-prophet` and, through it, `synth-core`.

## Status

The Daisy platform contains an Embassy-based board support package and the
`noctum-micro` firmware. The Raspberry Pi platform is in development.
