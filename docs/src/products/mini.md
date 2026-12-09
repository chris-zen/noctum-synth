# Mini (In Development)

**Instrument:** [Prophet Rev2](../instruments/prophet-rev2/overview.md) · **Platform:** [Raspberry Pi Zero 2 W](../platforms/rpi.md) · **Voices:** not yet determined

A Raspberry Pi–class model between Micro and Pro, targeting the Raspberry Pi
Zero 2 W. Buildroot appliance images and the `synth-rpi` userspace firmware live
under [`hardware/rpi/`](../../../hardware/rpi). See the
[Raspberry Pi hardware guide](../platforms/rpi.md) for build, flash, and bench
workflows.

Voice count, internal sample rate, and physical I/O remain TBD until on-device
performance evaluation completes.

## Raspberry Pi Zero (discarded)

An earlier attempt targeted the original Raspberry Pi Zero. That path was
discarded because the board could not host even a single voice.
