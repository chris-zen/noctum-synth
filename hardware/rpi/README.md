# Raspberry Pi (Buildroot)

Buildroot-based appliance images for the Raspberry Pi family. Each board has
**dev** and **prod** defconfigs; dev images add SSH and developer tooling, prod
images run the synth service only. Orange Pi boards live in
[`../orange-pi/`](../orange-pi/README.md).

| Board | `make` targets | Noctum model | Dev SSH | `noctum` features | Notes |
| --- | --- | --- | --- | --- | --- |
| Pi Zero W | `zero-dev`, `zero-prod` | — | USB gadget | `perf-zero` | ARMv6; buildable but too slow for real-time polyphony |
| Pi Zero 2 W | `zero2-dev`, `zero2-prod` | [Mini](../../docs/src/models/mini.md) | USB gadget | `perf-zero2` | Primary Mini platform |
| Pi 3 (3B / 3B+ / 3A+) | `rpi3-dev`, `rpi3-prod` | — | Ethernet / Wi‑Fi | `perf-zero2` | No USB OTG gadget |
| Pi 4 | `rpi4-dev`, `rpi4-prod` | [Pro Digital](../../docs/src/models/pro-digital.md) | USB gadget (USB‑C) | `perf-rpi4` | `wide-4`, `filter-all`, `serde`, `osc-blep` |

The Zero and Zero 2 W images use USB audio. The Pi 3 image uses the onboard
headphone jack. The Pi 4 image starts on the headphone jack and supports
switching with `/etc/init.d/S99noctum audio usb` or
`/etc/init.d/S99noctum audio onboard`.

Image outputs land under `images/<target>/sdcard.img` (e.g. `images/zero2-dev/sdcard.img`).

Docker image: `noctum-rpi-buildroot:2024.02.9-rust1.93` (rustup 1.93 —
Buildroot’s rust-bin is too old for this tree).

## Headless SSH (dev images)

### Zero / Zero 2 W / Pi 4 (USB Ethernet gadget)

1. Flash `images/zero2-dev/sdcard.img` (or `rpi4-dev` / `zero-dev`).
2. Power the Pi; for **Pi 4**, connect the host to the **USB‑C** data/OTG port
   (power the board separately via GPIO/header or a Y‑cable — USB‑C is also the
   power jack). For **Zero / Zero 2**, use the USB **data** port (not power-only).
3. On macOS, a USB Ethernet interface should appear (CDC ECM).
4. The Pi runs a DHCP server on that link (`192.168.42.2`–`.20`) **without** a
   default gateway, so Wi‑Fi keeps internet while USB Ethernet is only used for
   `192.168.42.0/24`. Leave the Mac interface on DHCP — it should get e.g.
   `192.168.42.2` (not a 169.254 self-assigned address). Then:

```bash
ssh root@192.168.42.1
# password: noctum
# login shell: zsh + Oh My Zsh (risto theme)
```

If the Mac is already self-assigned, renew DHCP (toggle the interface, or
unplug/replug USB). Manual static `192.168.42.2/24` still works.

### Raspberry Pi 3 (Ethernet / Wi‑Fi)

Pi 3B/B+ has no USB OTG gadget. Use onboard Ethernet and/or Wi‑Fi instead.

1. Flash `images/rpi3-dev/sdcard.img`.
2. Wire Ethernet to your LAN (DHCP client on `eth0`), **or** configure Wi‑Fi
   before/after first boot (see below).
3. Find the Pi’s address on your LAN (router DHCP leases, or HDMI console
   `ip addr`), then:

```bash
ssh root@<pi-lan-ip>
# password: noctum
```

**Wi‑Fi:** create `/data/config/wpa_supplicant.conf` on the data partition
(partition 3). Easiest after first boot over Ethernet, or by mounting the
card’s data partition on the host:

```bash
# on the Pi (or edit the file on the mounted data partition)
cp /etc/wpa_supplicant.conf.example /data/config/wpa_supplicant.conf
# edit SSID/PSK, then:
/etc/init.d/S10network restart
```

Example contents:

```
ctrl_interface=/var/run/wpa_supplicant
update_config=0
country=GB

network={
	ssid="YOUR_SSID"
	psk="YOUR_PASSPHRASE"
	key_mgmt=WPA-PSK
}
```

An example is also copied to `/data/config/wpa_supplicant.conf.example` on
first boot. Credentials stay on `/data` so they survive rootfs reflash.

Dev images reuse a **stable SSH host identity** stored outside git at
`hardware/rpi/local/ssh-host-keys/` (created on first image build /
`ensure-ssh-host-keys`). Private keys are never committed. After the first
accept, clear a stale known_hosts entry if needed:

```bash
ssh-keygen -R 192.168.42.1   # Zero USB
ssh-keygen -R <pi-lan-ip>    # Pi 3
```

Optional: copy `external/rootfs-overlay/dev/root/.ssh/authorized_keys.example` to
`authorized_keys` (gitignored), add your pubkey, and rebuild.


## Why Docker

Buildroot must run in a **Linux** environment. Native macOS builds are
unsupported (filesystem and host-tool incompatibilities). All image builds go
through Docker.

## Prerequisites

- Docker Desktop (or another Linux container runtime)
- Git submodule for Buildroot

```bash
git submodule update --init hardware/rpi/buildroot
```

## Build

From `hardware/rpi/`:

```bash
make help
make docker-image          # once (also auto-built on first image make)
make zero2-dev             # AArch64 Zero 2 W, development
make zero2-prod
make rpi4-dev              # AArch64 Pi 4, USB-C gadget + desktop DSP features
make rpi4-prod
make rpi3-dev              # AArch64 Raspberry Pi 3 (3B / 3B+ / 3A+)
make rpi3-prod
make zero-dev              # ARMv6 Zero W (legacy / too slow for RT)
make zero-prod
```

Outputs are built inside the Docker volume `noctum-rpi-buildroot-output`
(mounted at `/output`) and exported to `images/<config>/sdcard.img` on the host.
Download cache stays in `dl/` on the host.

Equivalent:

```bash
./scripts/build.sh zero-dev
```

## Deploy noctum binary (no reflash)

Copies `noctum`, `bench-dsp`, and `bench-factory-banks` over SSH and restarts
`S99noctum`.

**Fast path (SDK):** extract the Buildroot SDK once, then deploy is cargo-only
(no package `dirclean`):

```bash
make -C hardware/rpi sdk-extract PLATFORM=zero2-dev
make -C hardware/rpi deploy PLATFORM=zero2-dev HOST=192.168.42.1
```

When `hardware/rpi/local/sdk/<platform>/` exists, deploy uses it automatically.
Force with `USE_SDK=1`, or fall back to a full Buildroot noctum package rebuild
with `USE_SDK=0`. Default `PLATFORM` for deploy/bench scripts is `zero2-dev`.

`SKIP_BUILD=1` scp’s the last built binaries only. Requires a running **dev**
image with SSH.

## Remote DSP benches

Cross-build, deploy, stop `S99noctum`, run a bench on the board, stream stdout
to this terminal (`ssh -t`), then restart the service:

```bash
make -C hardware/rpi bench-dsp PLATFORM=zero2-dev HOST=192.168.42.1
make -C hardware/rpi bench-factory PLATFORM=zero2-dev HOST=192.168.42.1 \
  SYSEX=/path/to/Rev2_Programs_v1.0.syx
```

Optional: `NOCTUM_PERIOD_FRAMES=512`, `SKIP_BUILD=1`, `RESTART=0`.

## Flash

Host-side (needs the block device). On macOS, `dd` runs via `sudo`:

```bash
make flash PLATFORM=zero2-dev DEVICE=/dev/rdiskN
```

Find `N` with `diskutil list` (use the whole-disk `rdiskN`, not a partition).
You must type the device path to confirm. Refuses common system disks.

## Pins

| Component | Version |
|-----------|---------|
| Buildroot | `2024.02.9` (submodule) |
| Docker image | `noctum-rpi-buildroot:2024.02.9-rust1.93` |
| Rust (cross) | rustup `1.93.0` in Docker (`arm-unknown-linux-gnueabihf`, `aarch64-unknown-linux-gnu`) |
| Kernel | Raspberry Pi linux `17f135b742c4…` (via Buildroot defconfig) |

Zero 2 W and Raspberry Pi 3/4 images use AArch64. Zero / Zero 2 / Pi 4 enable
DWC2 dual-role for USB OTG gadget mode (Pi 4: USB‑C). Pi 3 keeps DWC2 host-only
(LAN9514 hub) and uses Ethernet/Wi‑Fi for SSH.

SD layout: FAT boot (256M) + ext4 rootfs + ext4 `/data` (512M).

## Notes

- Do **not** run `make` inside `buildroot/` on the host macOS machine.
- Build trees live on a Docker volume (bind-mounted `output/` breaks chmod on macOS).
If a long build stalls, check `docker ps` for a paused container and run
`docker unpause <id>` (Docker Desktop may pause after host sleep).
- `deploy.sh` rebuilds and scp’s `noctum` over SSH (dev images).
- Host Rust/Cargo for the noctum package is deferred to a later phase.
