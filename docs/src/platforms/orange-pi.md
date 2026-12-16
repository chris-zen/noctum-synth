# Orange Pi Zero 2W

The 1 GB Orange Pi Zero 2W runs the Noctum Mini evaluation image. The
[Mini guide](../products/mini.md) covers USB MIDI, audio, and Wi-Fi setup.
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

The [Wi-Fi setup section](../products/mini.md#set-up-wi-fi) shows how to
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
