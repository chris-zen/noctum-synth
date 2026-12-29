# Noctum Micro

The Micro is a [Daisy Seed 1.1](../../developers/platforms/daisy.html) with a
3.2" screen and five encoders. It plays [Hesper](../instruments/hesper/overview.md);
[how to build it](../../developers/platforms/daisy.html#build-and-run) is in the
developer guide, and [the wiring](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/README.md#wiring)
beside the firmware. It also runs without a screen.

## Builds

| Build | Voices | Engine rate | Stack and Split |
| --- | --: | --- | --- |
| `micro-6` (default) | 6 | 24 kHz | two layers of 3 voices |
| `micro-4` | 4 | 24 kHz | two layers of 2 voices |
| `micro-3` | 3 | 32 kHz | one layer plays |
| `micro-1` | 1 | 48 kHz | one layer plays |

Fewer voices leave time to run the sound at a higher rate. Output is always
48 kHz. All use the Analog OTA Lite filter, a four-stage cascade fitted to a
Novation Peak, with 2 or 4 poles and self-oscillation.

## Connections

| Connection | For |
| --- | --- |
| USB | MIDI, recording the stereo output at 24 bits and 48 kHz, firmware updates |
| 3.5 mm | Stereo line output |

The LED on the board pulses on MIDI and flashes three times after an audio
overload.

## Programs

8 banks of 128 programs, each with both layers. Load one with Bank Select and
Program Change or in the Patches view. Program dumps sent over MIDI are
[saved](../instruments/hesper/patches.md#micro). Edits made on the panel are not
saved yet.

## Selkie

[Selkie](../instruments/selkie/overview.md) runs on the same hardware with one
voice, so far only [started with a debug probe](../../developers/platforms/daisy.html#selkie).
The installed firmware is back after the next power-up.
