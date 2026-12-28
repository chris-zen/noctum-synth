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

That capture predates the move to `synth-prophet`. Current load, underrun and
temperature measurements are in the
[Orange Pi performance page](../../docs/src/platforms/orange-pi.md#performance).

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

If `ssh`, `ping` and `nc` fail with `No route to host` while the Mac shows
`192.168.42.2` on the Noctum Mini interface, the board may be fine. macOS can
refuse local-network traffic from one app while another reaches the board.
Open System Settings → Privacy & Security → Local Network, switch on the app
that runs `ssh` (a terminal, or the Claude desktop app for its Terminal panel),
and restart that app. To tell the two causes apart, run `ping -c 3 192.168.42.1`
from another terminal app. If it works there, the board and cable are fine. A
reboot also takes the link down for about 15 s, and macOS keeps reporting the
failure for a further 20 s or so.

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
If either step fails, the board goes back to the network it had, or, if it had
none, the hotspot returns and offers another attempt.

Verify a connection from a dev SSH session:

```sh
wpa_cli -p /run/noctum-wifi/wpa -i wlan0 status | grep '^wpa_state='
ip -4 addr show dev wlan0
```

Look for `wpa_state=COMPLETED` and an address on the joined network. An
address of `192.168.53.1` indicates that the setup hotspot is still active.

### Changing the network later

The setup page stays up after the board has joined a network. Open
`http://<the board's address>` (the Network tab of the Settings view shows it)
in a browser on the same network. It asks for the **setup password**, the one in
`/data/config/noctum-setup-passphrase`, which the Network tab also shows; then
it scans, lists the networks and switches to the one you choose. If the board
cannot join the new network it goes back to the one it had and the page says
so. The page is served on the Wi-Fi interface only.

From the board, the Network tab has a **Disconnect** button while it is joined:
push its switch twice. It runs `noctum-wifi-disconnect`, which keeps the old
profile as `/data/config/wpa_supplicant.conf.previous`, restarts the setup
service and brings the hotspot back, with the same page on it. To undo it,
move the `.previous` file back and restart `S11wifi-setup`.

The service's page logic is checked on a computer, with no radio:

```bash
python3 -m unittest discover -s hardware/orange-pi/tests
```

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

## Front-panel screen

The images turn on SPI1 for the Noctum Mini's ILI9341 screen
([wiring](kicad/docs/prototype-wiring.md#screen-lcdwiki-msp3218-ili9341-spi)).
The board's device tree patch
([`0002`](external/board/zero2w/patches/0002-arm64-dts-orangepi-zero2w-spi1-panel.patch))
muxes only SCK (PH6, pin 23), MOSI (PH7, pin 19) and CS0 (PH5, pin 24) and adds
a spidev on it, so Linux shows `/dev/spidev1.0`. The kernel needs no other
change: the vendor configuration already has the Allwinner SPI driver, spidev
and the GPIO character device built in. MISO (PH8, pin 21) is not muxed because
it is encoder 2's A input, and DC (PH4, pin 18) and RESET (PI6, pin 22) stay
plain GPIOs that `display-test` drives through `/dev/gpiochip*`.

`display-test` is in both images. It resets and starts the controller, then
shows a test card, five solid colours and a sweeping bar, and prints how long a
frame takes. Nothing is read back from the screen, so you check it by eye. From
a dev SSH session:

```sh
ls /dev/spidev1.0
display-test            # about 15 seconds, leaves the test card up
display-test --hold     # stay on the test card
display-test --hz 24000000 --rgb   # override the 40 MHz default clock
```

`noctum` owns the screen and the encoder lines when its [front panel](#front-panel)
runs, so stop it first (`/etc/init.d/S99noctum stop`), or set `NOCTUM_PANEL=off`
in `/etc/noctum-env`.

On the test card, expect eight bars (white, yellow, cyan, green, magenta, red,
blue, black), a grey ramp, corner squares red (top left), green, blue and white,
a 1-pixel white border, and text that reads normally. A blank white screen means
the backlight is on but the controller did not start (check DC, RESET and CS).
Red and blue swapped means `--rgb`. A mirrored or turned picture means a
different `--rotation`. Snow or shifted rows mean the SPI clock is too high for
the wires: lower `--hz`.

The kernel and device tree are part of the image, so a new SD card image is
needed (`make opizero2w-dev`, then flash). To try only the program on a board
that already has the device tree, `make deploy PLATFORM=opizero2w-dev`.

## Noctum Remote (MIDI controls)

A MIDI controller can do what the encoders do, to use the Mini without them or
from a distance. The protocol is the Mini's own and sits beside the synth's:
it uses control changes **40 to 51**, which neither the Rev2 nor the
Prophet-08 map uses, on every MIDI channel (the Remote tab can pick one).
Those control changes never reach the synth when the remote is on, on the
channels it listens to.
It is on by default.

| CC | Control | Value |
| --- | --- | --- |
| 40 | Control encoder turn | relative |
| 41 to 44 | Value encoder 1 to 4 turn | relative |
| 45 | Control encoder push | 127 down, 0 up |
| 46 to 49 | Value encoder 1 to 4 push | 127 down, 0 up |
| 50 | Sequencer start / stop, from any view | 127 down toggles, 0 up |
| 51 | Shift | 127 down, 0 up |

- Relative values are two's complement: 1 is one detent clockwise, 127 one
  anticlockwise, 2 and 126 two, 0 no movement. Set the controller's encoders to
  the mode that sends this ("relative, two's complement"; the SL MkIII's
  encoders send it as `01` clockwise, `7f` anticlockwise).
- A value encoder turned by more than one detent per message spins, as a fast
  turn of the knob does (up to 8 per message).
- Pushes are separate down and up messages, so a button works as momentary.
  Holding the control encoder's push for half a second is the long press that
  opens the view menu.
- The remote reads the synth's port, or its own: with another port chosen on
  the Remote tab the Mini reads both.

The protocol is in `hardware/rpi/firmware/src/remote.rs`.

### Shortcuts

| Gesture | Does |
| --- | --- |
| Shift + control click | Edit the other layer (A or B) |
| Shift + value encoder 1 turn | Edit layer A (left) or B (right) |
| Shift + value push 1 / 2 / 3 / 4 | Go to Patches / Parameters / Mod Matrix / Sequencer |

The encoders have no shift key: holding the control push does the same for the
value encoders (not for the control click). The status bar shows the edited
layer, `A` or `B`, next to the title.

## Front panel

The Mini is one of two instruments, the Prophet Rev2 or
[Chimera](#instruments), and `noctum` runs the front panel of the one chosen.
The Rev2's UI is the one the Micro uses, from [`synth-prophet-rev2-panel`](../../synth-prophet-rev2-panel):
four views (Patches, Layers, Parameters, Sequencer, with the mod matrix), four
value encoders under the screen's columns and a control encoder. `noctum` is
the board: it samples the encoders, sends the pixels and reports what the audio
thread does.

It starts by itself when `/dev/spidev1.0` exists, so the Pi images that have no
screen are unchanged. The log (`/data/logs/noctum.log`) says
`front panel on /dev/spidev1.0 at 40000000 Hz`, or why it did not start; the
synth plays either way. Set these in `/etc/noctum-env`:

| Variable | Default | Meaning |
| --- | --- | --- |
| `NOCTUM_PANEL` | on if the SPI device exists | `on` or `off` |
| `NOCTUM_PANEL_HZ` | 40000000 | SPI clock; the default is `DEFAULT_SPI_HZ` in `src/screen/mod.rs` |
| `NOCTUM_PANEL_ROTATION` | 270 | 0, 90, 180 or 270 |
| `NOCTUM_PANEL_RGB` | off | `1` if red and blue are swapped |
| `NOCTUM_PANEL_REVERSED` | off | `1` turns every encoder's direction round (swaps A and B) |
| `NOCTUM_PANEL_SPI`, `NOCTUM_PANEL_CHIP` | `/dev/spidev1.0`, the H618 pin controller | other devices |

Thread placement and real-time settings (same file):

| Variable | Default | Meaning |
| --- | --- | --- |
| `NOCTUM_AUDIO_CPU` | 1 | core of the audio thread (`SCHED_FIFO` 80, memory locked); `off` leaves it free and renders on one thread |
| `NOCTUM_AUDIO_THREADS` | 3 | threads that render: the audio thread, then workers on cores 2, 3 and, for a fourth, the I/O core. `1` renders on the audio thread alone |
| `NOCTUM_FILTER_OVERSAMPLING` | unset | `off`, `x2` or `x4`; wins over the Settings page |
| `NOCTUM_IO_CPU` | 0 | core of the screen, encoder, MIDI and remote threads; `off` leaves them free |

The image also sets the `performance` governor and `sched_rt_runtime_us=-1`
at boot (`S03realtime`) and boots with `isolcpus=1-3 irqaffinity=0`, so
interrupts and every unpinned process stay on core 0. With the throttle off,
only the audio threads are real-time (and the encoder sampler, which sleeps
between samples): MIDI, remote and screen run at normal priority. Check on the
board: `grep Cpus_allowed_list /proc/$(pidof noctum)/task/*/status`,
`chrt -p <tid>`, `cat /sys/devices/system/cpu/isolated`, `cat /proc/cmdline`.

### Audio threads

Average / worst block, measured on the board on 2026-12-22: 512-frame periods
(10.67 ms), Analog OTA Cascade, nothing else running. Torture is the worst-case
patch in Stack mode. The factory corpus is all 512 programs with 16 notes held:
the average over all of them, the worst block of any, and how many programs
have a block over the budget.

| Threads | Torture, Off | Torture, x2 | Torture, x4 |
| --- | --- | --- | --- |
| 1 | 15.88 / 16.45 ms | 16.40 / 17.01 ms | 17.23 / 17.83 ms |
| 2 | 8.11 / 8.43 ms | 8.37 / 8.69 ms | 8.78 / 9.10 ms |
| 3 (default) | 5.56 / 5.84 ms | 5.73 / 6.03 ms | 6.02 / 6.32 ms |
| 4 | 4.36 / 4.56 ms | 4.49 / 4.72 ms | 4.70 / 4.90 ms |

| Threads | Factory, Off | Factory, x2 | Factory, x4 |
| --- | --- | --- | --- |
| 1 | 6.52 / 13.27 ms, 55 over budget | 6.99 / 14.11 ms, 90 over budget | 7.52 / 14.87 ms, 137 over budget |
| 2 | 3.45 / 6.74 ms | 3.69 / 7.20 ms | 3.99 / 7.65 ms |
| 3 (default) | 2.52 / 5.29 ms | 2.69 / 5.63 ms | 2.89 / 6.01 ms |
| 4 | 2.15 / 3.89 ms | 2.28 / 4.03 ms | 2.47 / 4.26 ms |

Three threads keep Torture under 60% of the period at Off and x2, and reach 60%
at x4 (6.40 ms, in Split mode).
The engine shares its voice blocks out in slices of 32 frames, so the four
blocks of Torture keep three threads busy; see
[Rendering a period](../../docs/src/instruments/prophet-rev2/engine-architecture.md#rendering-a-period).
A fourth thread saves about 1.2 ms more under Torture, but it shares core 0 with
the screen, MIDI and the network: it runs there for over 4 ms of every 10.7 ms,
ahead of all of them, and if the audio ever cannot keep up it can take the core
entirely.

Encoder pins, from the carrier PCB's map (`src/panel/pins.rs` has the table, as
A, B and push; the kicad `plan.md` has the header pins):

| Encoder | A | B | Push |
| --- | --- | --- | --- |
| Value 1 | PI4 | PI16 | PC12 |
| Value 2 | PI15 | PI12 | PI11 |
| Value 3 | PI10 | PI0 | PI9 |
| Value 4 | PH8 | PH9 | PI14 |
| Control | PI8 | PI7 | PI13 |

### Boot screen

Until `noctum` starts the screen is white (the backlight is wired to 3.3 V).
`/etc/init.d/S01splash` runs `splash` early in the boot, which starts the
controller and shows the Noctum logo; `noctum` then takes the screen over. The
first seconds, while U-Boot and the kernel start, stay white: nothing can drive
the controller before Linux has the SPI driver. Boards without
`/dev/spidev1.0` skip it.

### Check the encoders first

`encoder-test` reads the same 15 lines and prints what the panel would be told.
`noctum` holds the lines, so stop it first:

```sh
/etc/init.d/S99noctum stop
encoder-test                 # 30 s; --reversed, --seconds N
/etc/init.d/S99noctum start
```

At rest every line must read high. Turn each encoder both ways (one line per
click, +1 clockwise) and press each one. If `encoder-test` cannot request the
lines, the error names what holds them: the vendor device tree gives PI11 to
PI14 to `pwm1` to `pwm4`, and if those hold the pins, give the `pwm1` to `pwm4`
nodes an empty `pinctrl-0 = <>;` (do not disable them: the PWM driver needs the
nodes). It also reports whether the pin controller accepted the internal
pull-ups; if not, fit the 10 kΩ resistors.

### Settings

The last entry of the view menu (hold the control encoder) is **Settings**,
with six tabs. Turn the control encoder to change tab; each page has up to four
items above the value encoders, drawn like the parameters.

| Tab | Item | Does |
| --- | --- | --- |
| Synth | Instrument | `Rev2` (the default) or `Chimera`, applied with the lit Apply button ([Instruments](#instruments)) |
| Audio | Output | Onboard DAC or the USB gadget. Not on an image with one output: the change is refused |
| Audio | Oversampling | Filter oversampling, `Off` (default), `x2` or `x4`, applied with the lit Apply button. Higher settings cost more time per period |
| MIDI | Input | `Auto` (the first port) or one of the raw MIDI ports, named by the sound card's id. A port that goes away, or another one chosen, is followed without a restart |
| MIDI | Channel | `Omni` or 1 to 16, one value in big letters that turning the encoder changes. Notes, controllers and the rest of the channel messages of other channels are dropped; the clock and other messages with no channel always pass |
| Remote | Remote | `Off` or `On` (the default), shown as the one value (turn right to enable): whether a MIDI controller can stand in for the encoders ([Noctum Remote](#noctum-remote-midi-controls)) |
| Remote | Input | `Auto` (the port the synth listens to) or another raw MIDI port, named by the sound card's id |
| Remote | Channel | `Omni` (every channel, the default) or 1 to 16, one value in big letters. Independent of the synth's channel |
| Patches | Autoload | `Off` (the default) or `On`, shown as the one value (turn right to enable): whether turning the control encoder in the Patches view loads each program the cursor lands on |
| Network | Wi-Fi setup | While the setup hotspot is up: the network name to join, its password in plain text, the address to open afterwards, and a QR code that joins the hotspot with that password. Read the code on the phone's Wi-Fi settings or camera, then follow the portal. |
| Network | Addresses | Once the board is on a network: the Wi-Fi and Ethernet addresses, and over Wi-Fi the setup password and a hint to open the board's address in a browser to change the network. The USB gadget address is listed only where the image enables USB networking (the dev image) |
| Network | Disconnect | Only while joined over Wi-Fi: push twice to leave the network and bring the setup hotspot back (see [changing the network later](#changing-the-network-later)) |
| System | Reboot | The chip above the switch: asks first, then restarts the Mini |

The control encoder only moves through the tabs. The value encoders turn the
choice above them, and the chip above each encoder's switch is its button, as in
the parameters view. A choice that is costly to change, such as the audio output
and the MIDI input, only moves the cursor while you turn. The rightmost chip
becomes **Apply** and lights up; push the fourth encoder's switch to apply
everything that waits. The MIDI channel applies as you turn. The buttons of the
System tab and the Wi-Fi disconnect button open a dialog on the first push: push the second encoder to confirm, anything else cancels.
A small square marks the choice in use.

**Multi Mode**, on the MIDI tab, plays layer A from the chosen MIDI channel and
layer B from the next one. With no channel chosen (Omni), they are 1 and 2.

What you choose is kept in `/data/config/noctum-settings` (`NOCTUM_SETTINGS`
names another file), one `key=value` line each: `audio_output=onboard|usb`,
`instrument=rev2|chimera`, `midi_port=<card id>`, `midi_channel=0..15`,
`multi_mode=on|off`. The file wins over
`NOCTUM_AUDIO_OUTPUT` and `/etc/noctum-env`; `NOCTUM_MIDI_DEVICE` (a fixed
device path) wins over the stored port. Delete the file to go back to the
image's defaults. The MIDI choices apply even when the panel does not start.

### Instruments

Settings > **Synth** > Instrument chooses the Rev2 or Chimera. It applies at
once, with no restart, is kept across restarts, and the screen starts that
instrument's panel afresh: the status bar says `MINI` for the Rev2 and `CHIMERA`
for Chimera. Without a kept choice, or with one that cannot be read, the Rev2
plays.

- Only the chosen instrument plays and takes MIDI. The one left lets go of every
  note, pedal and wheel, its sequencer and arpeggiator stop, and the output fades
  out before the other comes in.
- Each keeps its own sound, edits and program, also across restarts.
- Audio output, MIDI input and channel, Master Volume, Noctum Remote, Autoload
  and the network are the board's: both use them. Filter oversampling and Multi
  Mode are the Rev2's and are not on Chimera's pages.
- Noctum Remote stands in for the encoders, so it drives Chimera's panel too.
  CC 50 (transport) does nothing there.

Chimera's voices render on the same [audio threads](#audio-threads) as the
Rev2. Its views are Patches, Parameters, the mod matrix and Settings.

**Chimera's programs** are the factory's (bank 1 in the list and over MIDI Bank
Select 0, read-only) and 128 user slots (Bank Select 1), in `chimera/` under the
programs directory. A user slot is `<slot>.json`, a patch file of the desktop
app with its `name` beside it; `edit.json` and `last` keep what plays. A save is
named after the program the sound came from. An empty slot loads nothing. A
first start plays the first factory patch. Patterns in a patch file are kept
when it is saved again, but the Mini does not play them and has no view of them.

**Chimera's MIDI** is that of the desktop app: notes, pitch wheel, mod wheel,
aftertouch, sustain, CC 68 (legato), CC 70 to 79 for the knobs, CC 7 (Master
Volume), CC 120, 121 and 123, Bank Select and Program Change. MIDI clock and
transport are followed with Parameters > MISC > Clock set to MIDI. The Rev2's
SysEx dumps are ignored while Chimera plays.

### Programs

The Mini stores the Rev2's 8 banks of 128 programs, one file each, in
`/data/programs` (`NOCTUM_PROGRAMS` changes it). A slot with no file is the init
patch. A file is a patch file (JSON) as the desktop app saves, for example
`0-004.json` for the fifth program of the first bank. Files are written through a
temporary one, so a cut of power leaves the old program or the new one.

In the Patches view:

- Turning the control encoder moves along the list and its click loads the
  program. The first value encoder filters by bank.
- Pushing the **second** value encoder (**Save**) asks whether to overwrite the
  program under the cursor with the patch that plays. The dialog names the slot
  and what is stored there; pushing the second encoder again saves, and
  anything else cancels.
- Pushing the **third** (**Init**) replaces the patch that plays with the init
  patch. It is not a stored program until it is saved.
- Pushing the **fourth** (**Play** / **Stop**, lit while the sequencer runs)
  starts or stops the sequencer, so patches can be tried with it playing. The
  Noctum Remote transport CC does the same from any view.
- The first encoder only turns: it is drawn as `< Bank 3 >`, not as a button.
  Settings > Patches > Autoload makes the control encoder load each program
  the cursor lands on as it turns; changing the bank filter loads nothing.

A slot with nothing stored is listed as `Init`.

A program dump sent over MIDI (from the Rev2 editor, for example) is stored in
its slot, and marks the program that plays as changed if it was written over.
A program edit buffer plays but is not a stored program.

The Mini continues where it was left. A moment after each change (never more
than once in two seconds) the patch that plays, edits included, is kept as
`edit.json` in the programs directory, with `last` naming the program it came
from and whether it was edited. A start loads them again, and the Patches view
marks the program as it did. The bank filter of the Patches view is kept in
`/data/config/noctum-settings`. The view, the sequencer state and held notes are
not kept, and edits made in the last two seconds before a power cut are lost.

Parameters > MISC > MIDI Ch. chooses the MIDI channel, the same one as Settings
> MIDI > Channel.

Parameters > MISC > Master sets the output level of the whole synth, the same
one as MIDI CC 7. The level is kept across restarts, and at -24 dB or lower the status bar shows
it in place of the meters.

### Programs by MIDI

Bank Select (CC 0 or CC 32, values 0 to 7) and then Program Change load a stored
program, on the channel the Mini listens to, as choosing it in the Patches view
does. Without a Bank Select, the bank is the last one chosen by MIDI, or the one
of the program that played at start. A bank chosen in the Patches view does not
change it.

With Multi Mode on, each of the two channels has its own bank, and a Program
Change loads layer A of the program into that channel's layer. The program on
screen is then marked as edited: saving it stores the mix of both layers that
plays.

### What does not work yet

- **Shift key** (PI5) is not read.
- Not checked by hand on the board yet: the encoders, and how the screen looks
  while the synth plays at full polyphony.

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
