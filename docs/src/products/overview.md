# Products

A product is an [instrument](../instruments/prophet-rev2/overview.md) on a
[platform](../platforms/overview.md) with a voice count. Today every model runs
the Prophet Rev2 and shares its patch format, MIDI protocol, and factory-preset
compatibility. They differ in platform, voice count, internal sample rate, and
physical I/O.

The naming convention combines the platform with the maximum voice count:
**Micro 4** is a Daisy Seed model with four voices, **Micro 1** is the same
platform configured for a single voice. **Micro 6**, with six voices, is the
default Micro model.

[Chimera](../instruments/chimera/overview.md) is not a product yet: its
firmware for the Daisy Seed has no screen and is only started by a debug probe.

| Model | Platform | Voices | Internal Rate | Output Rate | Status |
| --- | --- | --- | --- | --- | --- |
| [Micro 6](micro-6.md) (default) | Daisy Seed 1.1 | 6 | 24 kHz | 48 kHz | Supported |
| [Micro 4](micro-4.md) | Daisy Seed 1.1 | 4 | 24 kHz | 48 kHz | Supported |
| [Micro 1](micro-1.md) | Daisy Seed 1.1 | 1 | 48 kHz | 48 kHz | Supported |
| [Mini](mini.md) | Orange Pi Zero 2W | 16 | 48 kHz | 48 kHz | In development |
| [Pro Digital](roadmap.md#pro-digital) | Raspberry Pi 4 | TBD | TBD | TBD | In development |
| [Pro Analog](roadmap.md#pro-analog) | TBD | TBD | TBD | TBD | Far roadmap |

Models with fewer voices can run the engine at a higher internal rate on the
same hardware because fewer voice lanes consume fewer CPU cycles.
