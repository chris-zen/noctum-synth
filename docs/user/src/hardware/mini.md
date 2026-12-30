# Noctum Mini

The Mini is an [Orange Pi Zero 2W](../../developers/platforms/orange-pi.html)
(1 GB) with the same screen and encoders as the Micro. It plays
[Hesper](../instruments/hesper/overview.md) or
[Selkie](../instruments/selkie/overview.md) with 16 voices at 48 kHz. It is
**in development**.

## Choosing the instrument

Settings > **Synth** > Instrument, then Apply. It changes at once, and each
instrument keeps its own sound and programs.

## Settings

| Tab | Has |
| --- | --- |
| Synth | The instrument |
| Audio | Output (onboard or USB); Hesper's filter oversampling |
| MIDI | Input and channel; Hesper's Multi Mode; Selkie's [Send Changes](../instruments/selkie/midi.md#sending-changes) |
| Remote | A MIDI controller in place of the [encoders](../playing/front-panel.md#without-encoders) |
| Patches | Autoload: load each program as the cursor lands on it |
| Network | Wi-Fi setup, addresses, disconnect |
| System | Reboot |

The value encoders turn the choice above them. Choices that are costly to change
wait for **Apply**, under the fourth encoder.

## First boot on the Orange Pi Zero 2W

These steps use the `opizero2w-dev` image and a USB data cable. The Orange Pi
port marked **USB0**, beside the Wi-Fi antenna socket, carries both power and the
USB connection to your computer.

1. Insert the flashed microSD while the board is unplugged, then connect
   **USB0** to your computer. Allow the board to boot.
2. On the Mac, look for **Noctum Mini** in Audio MIDI Setup. The synth
   exposes USB MIDI and a stereo audio input at 48 kHz. Playback starts on
   the onboard DAC. To route it to USB over the dev image's USB SSH connection,
   run:

   ```sh
   ssh root@192.168.42.1 /etc/init.d/S99noctum audio usb
   ```

   Send MIDI to Noctum Mini in your DAW and monitor or record its stereo audio
   input. To return to the jack, run the same command with `audio onboard`.
3. If you also want the board on your Wi-Fi network, leave USB connected
   and follow the setup steps below.

If the Mac powers the board but sees no USB device, try a cable known to
carry data. If a data cable still produces no device, use the
[serial recovery instructions](../../developers/platforms/orange-pi.html#serial-and-hdmi).

## Set up Wi-Fi

1. Over the USB connection, display your unit's setup QR code:

   ```sh
   ssh -t root@192.168.42.1 noctum-wifi-setup-code
   ```

   The password for the **dev SSH login** is `noctum`. Your unit has a
   separate, randomly generated WPA2 hotspot password. If your phone can't
   read the terminal QR code, display that password in text:

   ```sh
   ssh -t root@192.168.42.1 noctum-wifi-setup-code --text
   ```

2. Scan the QR code or choose **Noctum Setup XXXXXX** in your phone's Wi-Fi
   settings and enter the hotspot password. The six-character suffix
   identifies your unit, so check it if more than one Noctum is nearby.
3. Open Android's **Wi-Fi sign-in** page or notification. If it doesn't
   appear, stay connected to the setup network and open
   [http://192.168.53.1](http://192.168.53.1) in your browser.
4. Pick your home network from the list and enter its password if prompted.
   The setup page supports open and WPA2-Personal networks. Noctum closes
   the hotspot while it tries your network. If **Noctum Setup** comes back,
   reconnect and try again. Once Noctum joins and gets an IP address, it
   saves the network and uses it on later boots.

The setup hotspot and USB setup-code command were verified on the Orange Pi
dev hardware, with automatic sign-in on Android. The production image builds
with the same portal and awaits a hardware boot test. It has no SSH, so its
onboarding needs a per-unit printed QR code or a future on-device screen.
