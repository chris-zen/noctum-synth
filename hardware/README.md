# Hardware

This directory contains the hardware implementation of Noctum. It is
intentionally outside the root Rust workspace: each hardware platform owns its
own firmware toolchain, build configuration, and release process.

## Layout

- `daisy/` contains the first supported hardware platform (Micro models).
- `rpi/` contains the Raspberry Pi Buildroot images and the `noctum` userspace firmware (a Pi 4 development image; the first Mini target, Pi Zero 2 W, was dropped).
- `orange-pi/` contains the Orange Pi Zero 2W Buildroot images (the Mini target); it shares the firmware and build tooling in `rpi/`.

Future platforms should be added as siblings of these. The firmware crates build on `noctum-hesper` and, through it, `noctum-core`.

## Status

The Daisy platform contains an Embassy-based board support package and the
`noctum-micro` firmware. The Raspberry Pi platform is in development.
