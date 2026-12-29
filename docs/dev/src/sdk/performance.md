# Measuring Performance

Production block timing and stage profiling answer different questions and need
separate builds: a profiling build does not generate the production code. Read
[DSP performance measurement](https://github.com/chris-zen/noctum-synth/blob/main/hardware/daisy/firmware/PERFORMANCE.md) before
measuring or comparing anything.

| Where | How |
| --- | --- |
| Computer | `voice_block_perf` and `filter_perf` in [Tools](tools.md), with core profiling off |
| Daisy | `make bench-dsp-<profile>`, `bench-factory-banks-<profile>`: [Measuring performance](../platforms/daisy.md#measuring-performance) |
| Orange Pi, Raspberry Pi | [On-device DSP benches](https://github.com/chris-zen/noctum-synth/blob/main/hardware/rpi/firmware/README.md#on-device-dsp-benches). Results of the Mini: [Performance](../platforms/orange-pi.md#performance) |
