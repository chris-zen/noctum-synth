# Patches and Preset Import

A patch holds both layers, the keyboard mode, the split point and each layer's
[patterns](../../features/sequencer.md).

## Desktop

Patches are files in the library (see
[Patches bar and browser](../../apps/desktop.md#patches-bar-and-browser)). To
import programs, turn on **Patches** for a MIDI input in Settings and send it a
Rev2 or Prophet '08 `.syx` file. Rev2 factory banks land in
`Factory/Prophet-Rev2`, Prophet '08 banks in `Factory/Prophet-08`, both
read-only unless **Edit factory patches** is ticked in **Settings** >
**General**, and everything else in `Imports/`.

## Micro

The Micro keeps 8 banks of 128 programs. Bank Select (CC 0 or CC 32) and Program
Change load one. A program dump sent to it is saved in the slot that it names.
The last program is loaded at power-up.

## Mini

The Mini keeps 8 banks of 128 programs, and continues where it was left. In the
**Patches** view the second key saves the sound that plays over the program under
the cursor, the third starts from the init sound, and the fourth plays or stops
the sequencer. Program dumps and Bank Select work as on the Micro.

## Sending factory presets

### Downloading the Presets

Sequential publishes the factory sound banks on their support site:

> <https://sequential.com/support/download/prophet-rev2-sounds/>

| Download | Contents |
|---|---|
| **Prophet Rev2 Factory Programs** | 4 factory banks (F1–F4) × 128 programs, plus 4 user banks (U1–U4) |
| **Prophet '08 Factory Programs** | 2 factory banks × 128 programs |

Each download is a `.zip` containing a `.syx` (SysEx) file and a ReadMe. The
factory presets list PDF (showing all program names) is also available on the
page.

Hardware program storage accepts both **Prophet Rev2** (`F0 01 2F 02 … F7`) and
**Prophet '08** (`F0 01 23 02 … F7`) Program Data. Rev2 banks 0–7 save to the
matching hardware bank. P08 bank 0 saves to hardware bank 4, P08 bank 1 to
hardware bank 5.

### Sending Presets

1. Connect the synthesizer so its MIDI input is available to the host.
2. Open a SysEx utility and set the destination to that MIDI port.
3. Send the `.syx` file. Each Program Data message saves the complete two-layer
   program, including mode and split point, into the encoded bank and program
   (Rev2: banks 0–7, P08: banks 0–1 → hardware banks 4–5, programs 0–127).
   Firmware applies USB backpressure while flash writes complete, so a full
   512-program dump can take on the order of a minute; wait for the transfer to
   finish before recalling.
4. Recall with Bank Select (CC0 or CC32, value 0–7) followed by Program Change.

Program Edit Buffer messages (`F0 01 2F 03 … F7` or `F0 01 23 03 … F7`) load
the live patch only and do not write program memory.

Send at a moderate rate so the device can accept each dump (SysEx Librarian
and MIDI-OX defaults are fine). Do not power-cycle mid-transfer: a full bank
set writes many flash sectors.

#### Mac OS — SysEx Librarian

[SysEx Librarian](https://www.snoize.com/SysExLibrarian/) is free software for
sending SysEx files on macOS.

1. Download and install SysEx Librarian.
2. Confirm the synthesizer's MIDI port appears in Audio MIDI Setup.
3. In SysEx Librarian, set the **Destination** to that port.
4. Drag the `.syx` file onto the SysEx Librarian window.
5. Click **Play**.

#### Windows — MIDI-OX

[MIDI-OX](http://www.midiox.com/) is free software for sending SysEx files on
Windows.

1. Download and install MIDI-OX.
2. Note the synthesizer's MIDI port name.
3. In MIDI-OX, go to **Options → MIDI Devices** and select that port as the
   output.
4. Go to **View → SysEx**, then **SysEx → Configure**. Set Low Level Output
   Buffers Size to 4096 and disable "Auto-adjust Buffer Delays".
5. From the Command Window menu, choose **Load File** and open the `.syx` file.
6. From the Command Window menu, choose **Send SysEx**.

#### Linux

Use `amidi` to send SysEx to the synthesizer's ALSA MIDI port:

```bash
amidi -p <port_name> -s path/to/file.syx
```

List ports with `amidi -l`.
