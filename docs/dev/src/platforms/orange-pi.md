# Orange Pi Zero 2W

The 1 GB Orange Pi Zero 2W runs the Noctum Mini evaluation image. The
[Mini guide](../../guide/hardware/mini.html) covers USB MIDI, audio, and Wi-Fi setup.
The repository's `hardware/orange-pi/README.md` records the build
configuration, test results, and Wi-Fi recovery commands.

## Build and flash

With Docker running, build the dev image from the repository root:

```sh
git submodule update --init hardware/rpi/buildroot
make -C hardware/orange-pi opizero2w-dev
```

The output is `hardware/orange-pi/images/opizero2w-dev/sdcard.img`. The
`opizero2w-prod` target builds the production image, which has no SSH.

On macOS, identify the whole microSD disk immediately before writing it:

```sh
diskutil list physical
make -C hardware/orange-pi flash PLATFORM=opizero2w-dev DEVICE=/dev/rdiskN
```

Replace `N` with the verified card number. The script asks you to confirm
the raw device path and enter your sudo password. Flashing erases the entire
card, including any saved Wi-Fi network or setup hotspot password. If the
device is busy, recheck the disk number, run `diskutil unmountDisk /dev/diskN`,
and retry.

## USB SSH

Insert the card while the board is unplugged, then connect a USB data cable
to **USB0**, beside the Wi-Fi antenna socket. The dev image provides USB
Ethernet at `192.168.42.1` and assigns the host an address by DHCP.

```sh
ssh root@192.168.42.1  # dev password: noctum
```

The [Wi-Fi setup section](../../guide/hardware/mini.html#set-up-wi-fi) shows how to
retrieve the unit's hotspot QR code or password over this connection.

## Serial and HDMI

For boot diagnostics, connect a **3.3 V USB-to-TTL adapter** to the 40-pin
header while USB0 is unplugged.

| Orange Pi physical pin | Serial adapter pin |
| --- | --- |
| 6 (GND) | GND |
| 8 (TX) | RX |
| 10 (RX) | TX |

Leave the adapter's power lead disconnected. Open the serial port at
**115200 baud, 8N1**, then connect USB0 to capture boot from U-Boot onward.
UART0 is verified through the login prompt on the 1 GB board.

The image also configures a console for the mini HDMI output, with a
keyboard on **USB1**. The HDMI display path still needs a hardware test.

## Performance

Measured on the 1 GB board on 2026-12-22 with the default three audio threads,
Analog OTA Cascade and 512-frame periods at 48 kHz (a budget of 10.67 ms per
period). Filter oversampling is a choice in Settings > Audio; the default is
`Off`. Every setting fits the budget.

### Torture

The worst-case patch (`noctum_hesper::instrument::stress`), 16 voices, 600 periods per
case. Times are average / worst period. No period was over budget.

| Layer mode | Off | x2 | x4 |
| --- | --- | --- | --- |
| Stack | 5.56 / 5.85 ms | 5.74 / 6.03 ms | 6.02 / 6.32 ms |
| Normal | 5.25 / 5.61 ms | 5.42 / 5.79 ms | 5.70 / 6.07 ms |
| Split | 5.56 / 5.93 ms | 5.73 / 6.11 ms | 6.01 / 6.40 ms |

Stack with the arpeggiator at Off took 5.63 / 5.97 ms, and `Auto` (x4 at this
rate) 6.02 / 6.33 ms. A run of 10 minutes of audio in Stack at Off had a worst
period of 6.15 ms and none over budget.

### Factory programs

All 512 programs with 16 notes held, eight scenarios each (patch change,
attack, steady, controller motion, edit and layer mode changes).

| | Off | x2 | x4 |
| --- | --- | --- | --- |
| Average over all cases | 2.51 ms | 2.68 ms | 2.89 ms |
| Highest average of a case | 4.99 ms | 5.33 ms | 5.71 ms |
| Worst period | 5.29 ms | 5.63 ms | 6.01 ms |
| Programs over budget | 0 | 0 | 0 |

### Per stage

Work per period by stage, in ms, from a separate profiled pass on **one**
thread. The instrumentation adds time and the stages share three threads when
playing, so compare them with each other, not with the period budget. The
factory column is the heaviest program (bank 3, program 67).

| Stage | Torture Off | Torture x2 | Torture x4 | Factory Off | Factory x2 | Factory x4 |
| --- | --- | --- | --- | --- | --- | --- |
| Envelopes and modulation | 9.11 | 9.11 | 9.09 | 7.49 | 7.55 | 7.53 |
| Oscillators | 3.71 | 3.67 | 3.72 | 3.32 | 3.34 | 3.35 |
| Filter | 1.26 | 1.83 | 2.62 | 0.93 | 1.39 | 1.89 |
| Amplifier and pan | 2.28 | 2.28 | 2.28 | 2.88 | 2.92 | 2.94 |
| Effects | 1.93 | 1.93 | 1.93 | 0.06 | 0.06 | 0.06 |
| Master output | 0.08 | 0.08 | 0.08 | 0.07 | 0.07 | 0.07 |

The patch is not the costliest in every stage: that factory program spends more
in amplifier and pan.

### Live run and soak

The service with the panel attached, fed over USB MIDI with each factory
program, 16 held notes and continuous controller changes, at Off with the
onboard output:

| Part | Duration | Underruns | SoC temperature, average / highest |
| --- | --- | --- | --- |
| All 512 programs, 2.5 s each | 23 min | 0 | 54 / 57 °C |
| The 20 heaviest programs, 15 s each | 10 min | 0 | 57 / 58 °C |
| All programs, 6 s each | 2.5 h | 0 | 54 / 57 °C |

The CPU stayed at 1.512 GHz. The benches reached 66 °C, well under the 85 °C at
which the kernel starts to throttle. The USB output was not part of this run.

To repeat the measurements, see
[On-device DSP benches](https://github.com/chris-zen/noctum-synth/blob/main/hardware/rpi/firmware/README.md#on-device-dsp-benches).
