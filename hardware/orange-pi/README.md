# Orange Pi (Buildroot)

Buildroot appliance images for the **Orange Pi Zero 2W (1 GB)**, Allwinner H618.
On the 1 GB board, `opizero2w-dev` boots Linux 6.1.31 from SD via U-Boot
and extlinux and reaches the UART0 login prompt. The boot log confirms
the AXP313A probe and mounts of the root and data partitions. It also
reports successful startup of sshd and `noctum` and creation of
`wlan0`. The board binds the Noctum Mini gadget to MUSB and assigns
`192.168.42.1/24` to `usb0`. With a replacement USB cable, macOS
enumerated Noctum Mini, obtained `192.168.42.2` via DHCP, and connected
over SSH. A six-note CoreMIDI chord produced stereo USB audio at 48 kHz
with no clipping or xruns logged during the test. Noctum used 45–50%
of one CPU core in two samples during that chord. The Wi-Fi radio found
nearby access points. Both images build. The production image still needs
a hardware boot test. On the dev board, Android opened the captive portal,
Noctum joined the selected network and received an IPv4 address, and the
setup hotspot closed. The Wi-Fi config was saved with permissions `0600`.

| `make` target | Image |
| --- | --- |
| `opizero2w-dev` | SSH and developer tooling |
| `opizero2w-prod` | Synth service and Wi-Fi setup |

This folder holds the board's Dockerfile, defconfigs, boot files and Wi-Fi
firmware package. The Buildroot submodule, `noctum` firmware, noctum package,
rootfs overlays and scripts are shared with [`../rpi/`](../rpi/README.md), which also documents deploy,
benches and the SDK. Run those `make` targets from here.

Both Orange Pi images build the synth for `aarch64-unknown-linux-gnu`
with `-C target-cpu=cortex-a53` and the `perf-opizero2w` profile, which
uses the four-lane NEON DSP backend. SDK builds use the same settings.
On the dev board, Linux reports `asimd` in `/proc/cpuinfo`, so NEON is
already available to the synth without a kernel configuration change.
The tuned dev executable ran on the board and produced stereo USB audio
at 48 kHz from a six-note USB MIDI chord, with zero synth underruns
logged during a seven-second capture.

The measurements above predate the move to `synth-prophet`. The profile now
runs the Analog OTA Lite filter with oversampling in place of the removed
gain-limited model, and its load has not been measured on the board.

## Build and flash

Buildroot needs Linux, so builds run in Docker, on macOS too. From
`hardware/orange-pi/`, with Docker running:

```bash
git submodule update --init ../rpi/buildroot
make docker-image        # optional: the first build does it
make opizero2w-dev
```

The image lands in `images/opizero2w-dev/sdcard.img`. Use the
`opizero2w-prod` target for the production image. Build trees stay on the
Docker volume `noctum-orangepi-buildroot-output`. Downloads are cached
in `../rpi/dl/`.

On macOS, identify the whole microSD disk immediately before flashing.
Its disk number can change after reconnection or reboot.

```bash
diskutil list physical
make flash PLATFORM=opizero2w-dev DEVICE=/dev/rdiskN
```

Replace `N` with the verified card number. The script asks you to retype
the raw device path and enter your sudo password. Flashing erases the entire
card, including `/data`, the saved Wi-Fi network, and the setup password.
If macOS reports `Resource busy`, confirm the disk number, run
`diskutil unmountDisk /dev/diskN`, then retry without removing the card.

## First boot and USB SSH

Insert the card while the board is unplugged. Use a known data-capable USB-C
cable from the host to **USB0**, the port nearest the Wi-Fi antenna socket
marked `ANT`. This connection also powers the board. When the dev image
boots, USB Ethernet should give the host an address such as `192.168.42.2`
via DHCP.

```bash
ssh root@192.168.42.1   # password: noctum
```

The dev image accepts SSH only over USB Ethernet. The production image has no SSH.

On a host-key warning, compare the advertised ED25519 fingerprint with the
one from the build. When they match, remove the stale entry and reconnect.

```bash
ssh-keygen -lf ../rpi/local/ssh-host-keys/ssh_host_ed25519_key.pub
ssh-keygen -R 192.168.42.1
```

The macOS host should expose **Noctum Mini** as a MIDI device and as a
two-channel, 48 kHz USB audio input. For audio and MIDI setup, see the
[Noctum Mini guide](../../docs/src/products/mini.md#first-boot-on-the-orange-pi-zero-2w).

## Wi-Fi setup and recovery

Follow the [Noctum Mini setup steps](../../docs/src/products/mini.md#set-up-wi-fi)
to join the WPA2 hotspot and use the captive portal. Each unit's setup SSID
ends in the last six hex digits of its Wi-Fi MAC address. The password is
generated independently and stored with permissions `0600` in
`/data/config/noctum-setup-passphrase`. All units use the same portal address
on their separate setup networks.

```bash
ssh -t root@192.168.42.1 noctum-wifi-setup-code
ssh root@192.168.42.1 noctum-wifi-setup-code --text
```

The first command renders a QR in the terminal. Use the second if terminal
row spacing makes the QR hard to scan. The command also accepts `--payload`
for a display that renders its own QR code. Treat all three outputs as
credentials. Git ignores the two device credential files, and the build
starts with an empty data partition.

On the setup hotspot, DHCP directs the phone to Noctum for DNS and the
portal redirects HTTP connectivity checks to `http://192.168.53.1`. The
setup services are confined to the hotspot interface. When the board starts
joining the chosen network, the hotspot closes. Noctum saves the new profile
to `/data/config/wpa_supplicant.conf` only after association and DHCP succeed.
If either step fails, the hotspot returns and offers another attempt.

Verify a connection from a dev SSH session:

```sh
wpa_cli -p /run/noctum-wifi/wpa -i wlan0 status | grep '^wpa_state='
ip -4 addr show dev wlan0
```

Look for `wpa_state=COMPLETED` and an address on the joined network. An
address of `192.168.53.1` indicates that the setup hotspot is still active.

If the saved network is unavailable at boot, the board tries it before
reopening setup. To switch networks while the old one is still reachable,
back up the profile on the board and restart the Wi-Fi setup service:

```sh
backup=$(mktemp /data/config/.wpa_supplicant.conf.XXXXXX) &&
  mv /data/config/wpa_supplicant.conf "$backup" &&
  /etc/init.d/S11wifi-setup restart
```

For manual configuration, use the example on the board and restart
`/etc/init.d/S11wifi-setup`. The format is the same as for the
[Pi 3](../rpi/README.md#raspberry-pi-3-ethernet--wifi).

## Serial and HDMI

If SSH is unavailable and a known data cable doesn't help, capture the boot
log with a **3.3 V USB-to-TTL serial adapter** at **115200 baud, 8N1**.
Unplug USB0 before wiring the Orange Pi's 40-pin header.

| Orange Pi physical pin | Serial adapter pin |
| --- | --- |
| 6 (GND) | GND |
| 8 (TX) | RX |
| 10 (RX) | TX |

Leave the adapter's power lead disconnected. Open the serial port and then
plug in USB0 so the capture includes U-Boot and the kernel. A working boot
shows the SD partitions mounting, the USB gadget binding, and a login prompt.
A mini HDMI display and a keyboard on **USB1** can also serve as a console.
The image enables that console, and the HDMI display still needs a hardware
test.

## Notes

| Component | Version |
| --- | --- |
| Kernel | [orangepi-xunlong/linux-orangepi](https://github.com/orangepi-xunlong/linux-orangepi) `71144529` (`orange-pi-6.1-sun50iw9`, 6.1.31) |
| U-Boot | `2024.07` |
| Trusted Firmware-A | `v2.12` (`sun50i_h616`, adds AXP313A support) |
| Wi-Fi firmware | [orangepi-xunlong/firmware](https://github.com/orangepi-xunlong/firmware) `dc163b0e` |

The kernel is Orange Pi's because mainline drives neither this board's HDMI nor
its Wi-Fi. Their branch was last updated in July 2024.

The U-Boot patch sets the H616 thermal sensor mode expected by the vendor
kernel. On the initial image, with TF-A v2.10 and no thermal patch, Linux
reported an AXP313A I²C timeout and waited for the SD root partition before
a GPU thermal trip shut down the board.

`noctum` plays on one output at a time. The Orange Pi image defaults to the
onboard DAC by setting `NOCTUM_AUDIO_DEVICE=hw:audiocodec,0` in
`/etc/noctum-env`. Set `NOCTUM_AUDIO_OUTPUT` to choose the startup route.
Use `/etc/init.d/S99noctum audio usb` or `/etc/init.d/S99noctum audio onboard`
to switch during playback without restarting the synth. A switch fades out over about 21 ms, closes the old PCM, opens the new one and
fades in. If the chosen output can't be opened (no codec, no USB host), noctum
stays silent and retries every second. The kernel exposes the DAC and its
line-out controls through ALSA. The Orange Pi image enables both stereo DAC
mixer paths at boot. On the dev board, switching to USB produced a recorded
48 kHz stereo signal, and switching to onboard produced audible sound at the
extension jack after correcting the ribbon orientation and enabling those
mixer paths on the running board.

The USB gadget runs on MUSB, which has only four IN endpoints, so the USB audio
device has no mute/volume controls. Noctum retries ALSA write timeouts
when the host is idle. On the 1 GB board, the same noctum process stayed
running without a host audio reader, played when capture started, and
stayed running after capture stopped.

SD layout: U-Boot at 8 KiB, then FAT boot (256M), ext4 rootfs and ext4 `/data`
(512M).
