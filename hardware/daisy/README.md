# Daisy platform

This directory contains the Daisy-based implementation of Noctum.

- `embassy-daisy/` is a reusable Embassy board support package.
- `firmware/` is the Daisy Seed application (`noctum-micro`), with
  `firmware/tools-micro/` (on-target factory-bank layout + flasher) and
  `firmware/tools-host/` (host compress, screen pictures).
- `kicad/` will hold Daisy-specific KiCad source files, such as the carrier or
  control board.

The local Cargo workspace currently supports Daisy Seed 1.1 audio at 48 kHz
with 32-frame blocks. The four
instruments are profiles in the [Makefile](Makefile): `make micro-4` builds and
runs one, and `make` alone lists them. `make selkie` runs
[another instrument](firmware/README.md#selkie), Selkie, from RAM, with a front
panel of its own on the same screen and encoders. See the package READMEs
and the [Daisy Seed](../../docs/dev/src/platforms/daisy.md) guide for API and
flashing details.
