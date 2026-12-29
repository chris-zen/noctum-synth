# Selkie's Engine

Selkie is the [`noctum-selkie`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-selkie) crate, `#![no_std]` on
`noctum-core`. Its [README](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md) is the reference for
every file, setting and limit; this page is the shape of it.

```mermaid
flowchart LR
    Keys["Notes, arpeggiator, sequencer"] --> Exciter
    Exciter --> Resonator --> Amp --> Sum["Sum of the voices"]
    Sum --> Delay --> Reverb --> Out["Output"]
```

- **Exciters and resonators** are shared parts, in `noctum_core::dsp::exciter` and
  `dsp::resonator`. They take hertz and seconds and sound alike at every sample
  rate. What a knob's 0 to 1 means is Selkie's, in `macros.rs`.
- **Voices.** A desktop build has 16, in blocks of four; the Daisy build has one.
  See [Voices](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md#voices).
- **Timbres.** One, two or four sounds play at once, each on an equal share of the
  voices, with its own patch, patterns, arpeggiator and effects. See
  [Timbres](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md#timbres).
- **Threads.** The engine is a [`PhasedEngine`](../../sdk/phased-rendering.md).
  Each sounding voice is a chain of its own; the calling thread sums them in voice
  order and runs the effects, so the output is the same on any number of threads.
- **Memory.** Nothing allocates. The host hands over one buffer of
  `delay_memory_len(sample_rate)` samples. See
  [Memory](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md#memory).
- **Files.** A patch file is versioned, and so are the Daisy's flash records. See
  [Frozen format](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md#frozen-format) before changing a
  parameter.

Hosts are [`noctum-desktop-selkie`](https://github.com/chris-zen/noctum-synth/tree/main/noctum-desktop-selkie), the Mini firmware
and the Daisy's [`selkie-micro`](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/README.md#selkie).
The cost on the Daisy, and the budget for a new engine, are in
[Cost on the Daisy](https://github.com/chris-zen/noctum-synth/blob/main/noctum-selkie/README.md#cost-on-the-daisy).
