# Noctum

Noctum is a platform of synthesisers. **Instruments** make the sound; they run on
your computer and on **hardware** of their own.

| Instrument | |
| --- | --- |
| [Hesper](instruments/hesper/overview.md) | A virtual analog polysynth with two layers, based on the architecture of the Prophet Rev2 |
| [Selkie](instruments/selkie/overview.md) | A synth of exciters and resonators |
| [Talos](instruments/talos/overview.md) | A drum synth of eight voices, on the desktop |

| Runs on | |
| --- | --- |
| [Desktop](apps/desktop.md) | macOS and Linux |
| [Micro](hardware/micro.md) | A Daisy Seed, a small screen and five encoders |
| [Mini](hardware/mini.md) | An Orange Pi Zero 2W, in development |

## Quick start on a computer

With [Rust](https://rustup.rs) 1.93 or newer installed, and on Linux the
development packages of ALSA, udev, GTK 3, xkbcommon and XCB:

```sh
git clone https://github.com/chris-zen/noctum-synth
cd noctum-synth
cargo run --release -p noctum-desktop
```

1. Choose an instrument at the left end of the top bar.
2. In **Settings**, pick the audio output and, if you have one, a MIDI input.
3. Play your keyboard, or turn on **Keys** to play from the computer keyboard.
4. Open the patch browser in the **Patches** bar and try the factory sounds.

## Quick start on hardware

The boards are built from source; there is no ready-made unit.

- **Micro**: [build and flash it](../developers/platforms/daisy.html), then see
  [Micro](hardware/micro.md).
- **Mini**: [build its card](../developers/platforms/orange-pi.html), then follow
  [first boot](hardware/mini.md#first-boot-on-the-orange-pi-zero-2w).

To work on Noctum itself, read the [developer guide](../developers/start.html).
