# Mini (In Development)

**Instrument:** [Prophet Rev2](../instruments/prophet-rev2/overview.md) · **Platform:** Orange Pi Zero 2W · **Voices:** not yet determined

A small Linux-board model between Micro and Pro, targeting the Orange Pi
Zero 2W. Its port is being done on a separate branch and is not part of this
tree yet.

Voice count, internal sample rate, and physical I/O remain TBD until on-device
performance evaluation completes.

## Earlier targets (discarded)

- **Raspberry Pi Zero 2 W** was the first Mini target. It was dropped because it
  is hard to source. The Buildroot images and `synth-rpi` firmware for it remain
  under [`hardware/rpi/`](../../../hardware/rpi) (see the
  [Raspberry Pi guide](../platforms/rpi.md)).
- **Raspberry Pi Zero** (the original) was dropped because the board could not
  host even a single voice.
