# Raspberry Pi

Build, flash, and bench guide for the Raspberry Pi appliance images (Pi 4, for development, and the dropped Pi Zero 2 W Mini). The
userspace crate is `noctum` under `hardware/rpi/firmware/`.

Images are built with Buildroot inside Docker (required on macOS). Full
commands, defconfigs, deploy/bench workflows, and USB-gadget SSH notes live in
[`hardware/rpi/README.md`](https://github.com/chris-zen/noctum-synth/blob/main/hardware/rpi/README.md).

## Prerequisites

- Docker (Buildroot host environment)
- Rust 1.93 (provided inside the Docker image; see `hardware/rpi/Dockerfile`)
- Initialised Buildroot submodule:

```sh
git submodule update --init hardware/rpi/buildroot
```

## Platforms

| Platform | Model | Buildroot defconfigs | `noctum` features |
| --- | --- | --- | --- |
| Raspberry Pi Zero 2 W | — (dropped as the Mini target: hard to source) | `noctum_zero2_dev`, `noctum_zero2_prod` | `perf-zero2` |
| Raspberry Pi 4 | Development only | `noctum_rpi4_dev`, `noctum_rpi4_prod` | `perf-rpi4` |
| Raspberry Pi 3 | — (SSH over LAN) | `noctum_rpi3_dev`, `noctum_rpi3_prod` | `perf-rpi3` |

Dev images expose SSH (USB Ethernet gadget on Zero 2 W / Pi 4, or LAN on
Pi 3). Prod images run the synth service only.

## Building an image

From `hardware/rpi/`:

```sh
make zero2-dev
```

Output: `images/zero2-dev/sdcard.img` (flash with `make flash PLATFORM=zero2-dev DEVICE=/dev/rdiskN`).

## Deploy and benches

Cross-build and copy binaries over SSH without reflashing:

```sh
make -C hardware/rpi deploy PLATFORM=zero2-dev HOST=192.168.42.1
make -C hardware/rpi bench-dsp PLATFORM=zero2-dev HOST=192.168.42.1
```

See [`hardware/rpi/firmware/README.md`](https://github.com/chris-zen/noctum-synth/blob/main/hardware/rpi/firmware/README.md)
for local `cargo` builds when a Buildroot SDK is extracted.
